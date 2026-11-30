//! Commands through Corral's terminal (Spike S4 step 4; TP-ACP-08, 09, 15). Corral serves an ACP
//! agent's terminal, so starting a command is a gated call (`acp.terminal`, `exec.shell`): the
//! policy decides it, a checkpoint shows the exact command, and only then does it start, in its
//! own process group, in the agent's folder, with a scrubbed environment. An approved request to
//! run a command covers starting exactly that command, once (TP-POL-13); anything else asks.
//! Reading its output, waiting, killing and releasing it act only on what was approved, and
//! whatever is still running when the run ends is killed.
#![cfg(all(unix, feature = "test-support"))]

use corral_adapters::acp::{AcpDriver, AgentCommand, Terminals, permission_tools};
use corral_adapters::agent::ToolSetup;
use corral_adapters::catalog::AgentRouter;
use corral_core::clock::ManualClock;
use corral_core::domain::ActionClass;
use corral_core::event::{CheckpointOpened, Event, EventBody, PolicyDecision};
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    EventLog, LogError, RunDriver, RunRequest, Supervisor, SupervisorConfig,
};
use corral_policy::{Approval, Policy, Profile, Scope};
use corral_tools::fs::{FsRead, FsWrite, Sandbox};
use corral_tools::{Answer, CheckpointDesk, ToolGateway};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Reads are allowed, writes and commands ask, anything unknown is denied.
const PROFILE: &str = r#"rules = [
  { class = "read.local", decision = "allow" },
  { class = "write.local", decision = "ask" },
  { class = "exec.shell", decision = "ask" },
]"#;

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("log").push(event.clone());
        Ok(())
    }
}

struct World {
    sup: Supervisor,
    log: Arc<MemLog>,
    desk: Arc<CheckpointDesk>,
    root: PathBuf,
    agent: AgentId,
}

fn world(name: &str) -> World {
    let root = std::env::temp_dir().join(format!("corral-acp-term-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("root");
    let root = std::fs::canonicalize(&root).expect("canonical root");
    let sandbox = Arc::new(Sandbox::new([root.clone()]).expect("sandbox"));
    let mut gateway = ToolGateway::new();
    gateway
        .register(Arc::new(FsRead::new(sandbox.clone())))
        .expect("fs.read");
    gateway
        .register(Arc::new(FsWrite::new(sandbox)))
        .expect("fs.write");
    for tool in permission_tools() {
        gateway.register(tool).expect("permission tool");
    }
    // Only PATH from Corral's own environment, so the test can see nothing else gets through.
    let path = std::env::var("PATH").unwrap_or_default();
    let terminals = Arc::new(Terminals::new(root.clone(), vec![("PATH".into(), path)]));
    gateway.register(terminals.tool()).expect("acp.terminal");
    let desk = Arc::new(CheckpointDesk::default());
    let n = Arc::new(AtomicU64::new(0));
    let setup = ToolSetup {
        policy: Policy::new(Profile::from_toml(PROFILE).expect("profile")),
        gateway: Arc::new(gateway),
        desk: desk.clone(),
        ids: Arc::new(move || format!("id-{}", n.fetch_add(1, Ordering::SeqCst) + 1)),
    };
    let command = AgentCommand {
        program: PathBuf::from(env!("CARGO_BIN_EXE_corral-fake-acp-agent")),
        args: Vec::new(),
        cwd: root.clone(),
        mapped: Vec::new(),
    };
    let agent = AgentId::from("claude-code");
    let driver: Arc<dyn RunDriver> = Arc::new(
        AcpDriver::new(command)
            .with_tools(setup)
            .with_terminals(terminals),
    );
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::new(
        SupervisorConfig::default(),
        Arc::new(AgentRouter::new(HashMap::from([(agent.clone(), driver)]))),
        log.clone(),
        Arc::new(ManualClock::at(1_000)),
    );
    World {
        sup,
        log,
        desk,
        root,
        agent,
    }
}

impl World {
    fn deploy(&self, prompt: &str) -> RunId {
        let run = RunId::from("r1");
        self.sup
            .deploy(RunRequest {
                run_id: run.clone(),
                agent_id: self.agent.clone(),
                session_id: SessionId::from("s1"),
                prompt: prompt.into(),
            })
            .expect("deploy");
        run
    }

    async fn done(&self) {
        tokio::time::timeout(Duration::from_secs(20), self.sup.wait_idle())
            .await
            .expect("the run ends");
    }

    fn bodies(&self) -> Vec<EventBody> {
        self.log
            .0
            .lock()
            .expect("log")
            .iter()
            .map(|e| e.body.clone())
            .collect()
    }

    /// What the agent said, all of it.
    fn said(&self) -> String {
        self.bodies()
            .into_iter()
            .filter_map(|b| {
                if let EventBody::ModelDelta(d) = b {
                    Some(d.text)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The `n`th checkpoint (from 1), once it opens.
    async fn checkpoint(&self, n: usize) -> CheckpointOpened {
        for _ in 0..400 {
            let opened: Vec<CheckpointOpened> = self
                .bodies()
                .into_iter()
                .filter_map(|b| {
                    if let EventBody::CheckpointOpened(c) = b {
                        Some(c)
                    } else {
                        None
                    }
                })
                .collect();
            if let Some(c) = opened.get(n - 1) {
                return c.clone();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("checkpoint {n} never opened: {:?}", self.bodies())
    }

    fn approve(&self, c: &CheckpointOpened) {
        self.desk
            .answer(
                &c.checkpoint_id,
                Answer::Approve {
                    how: Approval::Click,
                    scope: Scope::Once,
                },
            )
            .expect("approve");
    }

    fn deny(&self, c: &CheckpointOpened) {
        self.desk
            .answer(&c.checkpoint_id, Answer::Deny { note: None })
            .expect("deny");
    }

    /// The tools requested, in order, with their classes.
    fn requested(&self) -> Vec<(String, ActionClass)> {
        self.bodies()
            .into_iter()
            .filter_map(|b| {
                if let EventBody::ToolRequested(t) = b {
                    Some((t.tool, t.action_class))
                } else {
                    None
                }
            })
            .collect()
    }

    fn decisions(&self) -> Vec<PolicyDecision> {
        self.bodies()
            .into_iter()
            .filter_map(|b| {
                if let EventBody::PolicyDecided(p) = b {
                    Some(p.decision)
                } else {
                    None
                }
            })
            .collect()
    }

    /// How many checkpoints opened.
    fn opened(&self) -> usize {
        self.bodies()
            .iter()
            .filter(|b| matches!(b, EventBody::CheckpointOpened(_)))
            .count()
    }

    fn path(&self, name: &str) -> String {
        self.root.join(name).to_str().expect("utf-8").to_owned()
    }
}

#[tokio::test]
async fn tp_acp_09_an_approved_command_runs_with_one_checkpoint() {
    let w = world("shell");
    w.deploy("shell echo hi");
    let permission = w.checkpoint(1).await;
    assert!(
        permission.detail.contains("echo hi"),
        "{}",
        permission.detail
    );
    w.approve(&permission);
    w.done().await;
    assert_eq!(w.said(), "picked once; exit 0; hi\n");
    assert_eq!(
        w.requested(),
        [
            ("acp.execute".to_owned(), ActionClass::ExecShell),
            ("acp.terminal".to_owned(), ActionClass::ExecShell)
        ]
    );
    assert_eq!(w.opened(), 1, "one checkpoint for one command");
}

#[tokio::test]
async fn tp_acp_09_a_command_other_than_approved_asks_and_can_be_denied() {
    let w = world("swap");
    w.deploy("swap it");
    w.approve(&w.checkpoint(1).await);
    let start = w.checkpoint(2).await;
    assert!(start.detail.contains("echo bye"), "{}", start.detail);
    w.deny(&start);
    w.done().await;
    let said = w.said();
    assert!(said.starts_with("picked once; create failed:"), "{said}");
    assert!(!said.contains("bye\n"), "it didn't run: {said}");
}

#[tokio::test]
async fn tp_acp_08_a_command_the_agent_didnt_ask_about_asks_first() {
    let w = world("spawn");
    w.deploy("spawn echo hi");
    let start = w.checkpoint(1).await;
    assert!(start.detail.contains("echo hi"), "{}", start.detail);
    w.approve(&start);
    w.done().await;
    assert_eq!(w.said(), "exit 0; hi\n");
    assert_eq!(
        w.requested(),
        [("acp.terminal".to_owned(), ActionClass::ExecShell)]
    );
}

#[tokio::test]
async fn tp_acp_08_a_denied_command_never_starts() {
    let w = world("denied");
    let marker = w.path("ran");
    w.deploy(&format!("spawn touch {marker}"));
    w.deny(&w.checkpoint(1).await);
    w.done().await;
    assert!(w.said().starts_with("create failed:"), "{}", w.said());
    assert!(!std::path::Path::new(&marker).exists());
    assert!(matches!(
        w.decisions().as_slice(),
        [PolicyDecision::Ask { .. }, ..]
    ));
}

#[tokio::test]
async fn tp_acp_15_the_command_gets_a_scrubbed_environment() {
    let w = world("env");
    w.deploy("spawn env");
    w.approve(&w.checkpoint(1).await);
    w.done().await;
    let said = w.said();
    assert!(said.starts_with("exit 0; "), "{said}");
    assert!(said.contains("PATH="), "{said}");
    assert!(
        !said.contains("CARGO"),
        "nothing else from Corral's environment: {said}"
    );
}

#[tokio::test]
async fn tp_acp_15_a_variable_the_agent_sets_is_shown_and_passed() {
    let w = world("setenv");
    w.deploy("spawnenv GREETING=howdy printenv GREETING");
    let start = w.checkpoint(1).await;
    assert!(start.detail.contains("GREETING"), "{}", start.detail);
    w.approve(&start);
    w.done().await;
    assert_eq!(w.said(), "exit 0; howdy\n");
}

#[tokio::test]
async fn tp_acp_15_a_loader_variable_is_refused_without_asking() {
    let w = world("loader");
    w.deploy("spawnenv DYLD_INSERT_LIBRARIES=/tmp/x.dylib echo hi");
    w.done().await;
    assert!(w.said().starts_with("create failed:"), "{}", w.said());
    assert_eq!(w.opened(), 0);
}

#[tokio::test]
async fn tp_acp_15_a_command_outside_the_agents_folder_is_refused_without_asking() {
    let w = world("outside");
    w.deploy("spawnin /etc echo hi");
    w.done().await;
    assert!(w.said().starts_with("create failed:"), "{}", w.said());
    assert_eq!(w.opened(), 0);
}

#[tokio::test]
async fn tp_acp_15_output_keeps_the_end_up_to_the_limit() {
    let w = world("limit");
    w.deploy("spawnlimit printf 0123456789abcdef");
    w.approve(&w.checkpoint(1).await);
    w.done().await;
    assert_eq!(w.said(), "exit 0; truncated; 6789abcdef");
}

#[tokio::test]
async fn tp_acp_15_kill_stops_the_command() {
    let w = world("kill");
    w.deploy("killit");
    w.approve(&w.checkpoint(1).await);
    w.done().await;
    assert_eq!(w.said(), "signal SIGKILL");
}

#[tokio::test]
async fn tp_acp_15_a_command_left_running_is_killed_when_the_run_ends() {
    let w = world("orphan");
    let pidfile = w.path("pid");
    w.deploy(&format!("orphan {pidfile}"));
    w.approve(&w.checkpoint(1).await);
    w.done().await;
    assert_eq!(w.said(), "left it");
    let pid = std::fs::read_to_string(&pidfile).expect("pid");
    let pid = pid.trim();
    let mut alive = true;
    for _ in 0..60 {
        alive = std::process::Command::new("/bin/kill")
            .args(["-0", pid])
            .stderr(std::process::Stdio::null())
            .status()
            .expect("kill -0")
            .success();
        if !alive {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive, "the command it left running was killed");
}
