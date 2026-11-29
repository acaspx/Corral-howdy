//! A CLI agent's process (security model T14, T26; TP-ACP-01, 04, 05): launched in its own
//! process group with a scrubbed environment, run through the supervisor, and stopped with
//! everything it started. The agent is `corral-fake-acp-agent`, built with `test-support`.
#![cfg(all(unix, feature = "test-support"))]

use corral_adapters::acp::{
    AcpDriver, AcpSession, AgentCommand, AgentProcess, PASSED_ON, scrubbed_env,
};
use corral_adapters::catalog::AgentRouter;
use corral_core::clock::ManualClock;
use corral_core::event::{Event, EventBody, FailureReason};
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    EventLog, LogError, RunDriver, RunRequest, Supervisor, SupervisorConfig,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn fake(args: &[&str]) -> AgentCommand {
    AgentCommand {
        program: PathBuf::from(env!("CARGO_BIN_EXE_corral-fake-acp-agent")),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: std::env::temp_dir(),
        mapped: Vec::new(),
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("corral-acp-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

/// Whether `pid` is still a live process (a zombie counts as gone).
fn alive(pid: &str) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .expect("ps");
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

async fn gone_within(pid: &str, wait: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    !alive(pid)
}

async fn read_pid(path: &PathBuf) -> String {
    for _ in 0..200 {
        if let Ok(pid) = std::fs::read_to_string(path)
            && !pid.is_empty()
        {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the fake agent wrote no PID to {}", path.display());
}

#[test]
fn tp_acp_04_only_the_listed_variables_and_the_mapped_ones_are_passed_on() {
    let mut command = fake(&[]);
    command.mapped = vec![("NOTES_TOKEN".into(), "mapped".into())];
    let parent = [
        ("PATH", "/usr/bin"),
        ("HOME", "/Users/you"),
        ("OPENAI_API_KEY", "sk-not-a-real-key"), // gitleaks:allow (made-up test value)
        ("XAI_API_KEY", "xai-not-a-real-key"),   // gitleaks:allow (made-up test value)
        ("AWS_SECRET_ACCESS_KEY", "nope"),
        ("NOTES_TOKEN", "from-the-parent"),
        ("LANG", "en_US.UTF-8"),
    ]
    .map(|(n, v)| (n.to_owned(), v.to_owned()));
    let env = scrubbed_env(&command, parent);
    assert_eq!(
        env,
        [
            ("PATH".to_owned(), "/usr/bin".to_owned()),
            ("HOME".to_owned(), "/Users/you".to_owned()),
            ("LANG".to_owned(), "en_US.UTF-8".to_owned()),
            ("NOTES_TOKEN".to_owned(), "mapped".to_owned()),
        ]
    );
}

#[tokio::test]
async fn tp_acp_04_the_agent_sees_only_the_scrubbed_environment() {
    let command = fake(&[]);
    let env = scrubbed_env(&command, std::env::vars());
    let (mut process, stdout, stdin) = AgentProcess::spawn(&command, env).expect("spawn");
    let (session, mut updates) = AcpSession::open(stdout, stdin, command.cwd.clone())
        .await
        .expect("open");
    session.prompt("env").await.expect("the turn ends");
    let Some(corral_adapters::acp::AcpUpdate::Text(names)) = updates.recv().await else {
        panic!("the agent said its variables")
    };
    for name in names.split(',').filter(|n| !n.is_empty()) {
        // macOS adds a few of its own to every process (`__CF_USER_TEXT_ENCODING`, …).
        assert!(
            PASSED_ON.contains(&name) || name.starts_with("__") || name == "PWD" || name == "SHLVL",
            "{name} reached the agent"
        );
    }
    process.stop(Duration::from_secs(2)).await;
}

#[tokio::test]
async fn tp_acp_05_stop_takes_down_the_group_even_what_ignores_sigterm() {
    let dir = scratch("stop");
    let pidfile = dir.join("child.pid");
    let command = fake(&["--pidfile", pidfile.to_str().expect("utf-8")]);
    let (mut process, stdout, stdin) = AgentProcess::spawn(&command, Vec::new()).expect("spawn");
    let (session, _updates) = AcpSession::open(stdout, stdin, command.cwd.clone())
        .await
        .expect("open");
    let turn = tokio::spawn(async move { session.prompt("stubborn").await });
    let child = read_pid(&pidfile).await;
    assert!(alive(&child), "the agent's child is running");
    let started = tokio::time::Instant::now();
    process.stop(Duration::from_millis(500)).await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "stopped within the budget"
    );
    assert!(
        gone_within(&child, Duration::from_secs(2)).await,
        "the child that ignored SIGTERM is gone"
    );
    assert!(
        turn.await.expect("join").is_err(),
        "the turn ends when the agent does"
    );
}

#[tokio::test]
async fn tp_acp_05_dropping_the_process_kills_its_group() {
    let dir = scratch("drop");
    let pidfile = dir.join("child.pid");
    let command = fake(&["--pidfile", pidfile.to_str().expect("utf-8")]);
    let (process, stdout, stdin) = AgentProcess::spawn(&command, Vec::new()).expect("spawn");
    let (session, _updates) = AcpSession::open(stdout, stdin, command.cwd.clone())
        .await
        .expect("open");
    let turn = tokio::spawn(async move { session.prompt("stubborn").await });
    let child = read_pid(&pidfile).await;
    drop(process);
    assert!(
        gone_within(&child, Duration::from_secs(2)).await,
        "nothing outlives a dropped run"
    );
    turn.abort();
}

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("log").push(event.clone());
        Ok(())
    }
}

fn supervisor(command: AgentCommand) -> (Supervisor, Arc<MemLog>, AgentId) {
    let agent = AgentId::from("claude-code");
    let driver: Arc<dyn RunDriver> =
        Arc::new(AcpDriver::new(command).with_grace(Duration::from_secs(1)));
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::new(
        SupervisorConfig::default(),
        Arc::new(AgentRouter::new(HashMap::from([(agent.clone(), driver)]))),
        log.clone(),
        Arc::new(ManualClock::at(1_000)),
    );
    (sup, log, agent)
}

fn deploy(sup: &Supervisor, agent: &AgentId, prompt: &str) -> RunId {
    let run = RunId::from(format!("r-{prompt}").as_str());
    sup.deploy(RunRequest {
        run_id: run.clone(),
        agent_id: agent.clone(),
        session_id: SessionId::from("s-1"),
        prompt: prompt.into(),
    })
    .expect("deploy");
    run
}

fn bodies(log: &MemLog, run: &RunId) -> Vec<EventBody> {
    log.0
        .lock()
        .expect("log")
        .iter()
        .filter(|e| &e.run_id == run)
        .map(|e| e.body.clone())
        .collect()
}

#[tokio::test]
async fn tp_acp_01_a_run_streams_the_answer_and_completes() {
    let (sup, log, agent) = supervisor(fake(&[]));
    let run = deploy(&sup, &agent, "hello");
    tokio::time::timeout(Duration::from_secs(10), sup.wait_idle())
        .await
        .expect("idle");
    let said: Vec<String> = bodies(&log, &run)
        .into_iter()
        .filter_map(|b| {
            if let EventBody::ModelDelta(d) = b {
                Some(d.text)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(said, ["Hi ", "there"]);
    let events = bodies(&log, &run);
    assert!(
        events
            .iter()
            .any(|b| matches!(b, EventBody::ModelResponse(r) if r.text == "Hi there")),
        "{events:?}"
    );
    assert!(
        matches!(events.last(), Some(EventBody::RunCompleted(_))),
        "{events:?}"
    );
}

#[tokio::test]
async fn tp_acp_01_stop_cancels_the_turn_and_the_run_ends_cancelled() {
    let (sup, log, agent) = supervisor(fake(&[]));
    let run = deploy(&sup, &agent, "slow");
    for _ in 0..200 {
        if bodies(&log, &run)
            .iter()
            .any(|b| matches!(b, EventBody::ModelDelta(_)))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let started = tokio::time::Instant::now();
    sup.cancel(&run).await.expect("cancel");
    tokio::time::timeout(Duration::from_secs(5), sup.wait_idle())
        .await
        .expect("idle");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "Stop took {:?}",
        started.elapsed()
    );
    let events = bodies(&log, &run);
    assert!(
        matches!(events.last(), Some(EventBody::RunCancelled(_))),
        "{events:?}"
    );
}

#[tokio::test]
async fn tp_acp_01_an_agent_that_exits_mid_turn_fails_the_run() {
    let (sup, log, agent) = supervisor(fake(&[]));
    let run = deploy(&sup, &agent, "exit");
    tokio::time::timeout(Duration::from_secs(10), sup.wait_idle())
        .await
        .expect("idle");
    let events = bodies(&log, &run);
    assert!(
        matches!(events.last(), Some(EventBody::RunFailed(f)) if f.reason == FailureReason::Adapter),
        "{events:?}"
    );
}

#[tokio::test]
async fn tp_acp_01_a_program_that_isnt_there_fails_the_run() {
    let mut command = fake(&[]);
    command.program = PathBuf::from("/nonexistent/corral-agent");
    let (sup, log, agent) = supervisor(command);
    let run = deploy(&sup, &agent, "hello");
    tokio::time::timeout(Duration::from_secs(10), sup.wait_idle())
        .await
        .expect("idle");
    let events = bodies(&log, &run);
    assert!(
        matches!(events.last(), Some(EventBody::RunFailed(f)) if f.message.starts_with("The agent didn't start")),
        "{events:?}"
    );
}
