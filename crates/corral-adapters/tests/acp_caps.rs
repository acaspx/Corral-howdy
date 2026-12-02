//! An ACP agent's task starts only with room under its caps (TP-ACP-18; decided 2026-12-01).
//! Claude Code makes its own model calls, so Corral can't refuse one ahead (it stops a task whose
//! reported spend crosses a cap: TP-ACP-19). It can refuse to start one: a task needs at least
//! `START_ROOM_MICRO_USD` left under its run's cap, its monthly cap and the cap for all agents,
//! or the run fails `budget_hard_cap` and the agent is never launched.
#![cfg(all(unix, feature = "test-support"))]

use corral_adapters::acp::{AcpDriver, AgentCommand, START_ROOM_MICRO_USD};
use corral_core::budget::{BudgetConfig, LedgerConfig, LocalMonths, SpendLedger};
use corral_core::clock::ManualClock;
use corral_core::event::{Event, EventBody, FailureReason};
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{EventLog, LogError, RunRequest, Supervisor, SupervisorConfig};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NOW: u64 = 1_794_744_000_000;

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("log").push(event.clone());
        Ok(())
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("corral-acp-caps-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clear");
    }
    std::fs::create_dir_all(&dir).expect("folder");
    std::fs::canonicalize(&dir).expect("canonical")
}

/// The fake agent, through a shell that first notes it was launched in `launched`.
fn command(dir: &Path, launched: &Path) -> AgentCommand {
    let fake = env!("CARGO_BIN_EXE_corral-fake-acp-agent");
    AgentCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec![
            "-c".into(),
            format!("echo launched >> '{}'; exec '{fake}'", launched.display()),
        ],
        cwd: dir.to_path_buf(),
        mapped: Vec::new(),
    }
}

async fn run(name: &str, spent_this_month: u64) -> (Vec<Event>, bool) {
    let dir = folder(name);
    let launched = dir.join("launched");
    let ledger = Arc::new(SpendLedger::new(
        LedgerConfig::default(),
        LocalMonths::fixed(0).expect("utc"),
    ));
    let agent = AgentId::from("claude-code");
    ledger.seed(&agent, NOW, spent_this_month);
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::with_ledger(
        SupervisorConfig::default(),
        BudgetConfig {
            per_run_cap_micro_usd: 250_000,
        },
        Arc::clone(&ledger),
        Arc::new(AcpDriver::new(command(&dir, &launched)).with_reported_cost()),
        log.clone(),
        Arc::new(ManualClock::at(NOW)),
    );
    sup.deploy(RunRequest {
        run_id: RunId::from("r1"),
        agent_id: agent,
        session_id: SessionId::from("s1"),
        prompt: "hello".into(),
    })
    .expect("deploy");
    tokio::time::timeout(Duration::from_secs(20), sup.wait_idle())
        .await
        .expect("the run ends");
    let events = log.0.lock().expect("log").clone();
    (events, launched.exists())
}

fn kinds(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind().as_str()).collect()
}

#[tokio::test]
async fn tp_acp_18_with_room_the_task_starts_after_model_request() {
    let (events, launched) = run("room", 0).await;
    let kinds = kinds(&events);
    assert!(launched, "the agent started");
    let asked = kinds
        .iter()
        .position(|k| *k == "model.request")
        .expect("model.request");
    let said = kinds
        .iter()
        .position(|k| *k == "model.delta")
        .expect("it answered");
    assert!(asked < said, "{kinds:?}");
    assert_eq!(kinds.last(), Some(&"run.completed"), "{kinds:?}");
}

#[tokio::test]
async fn tp_acp_18_with_too_little_left_this_month_the_agent_never_starts() {
    let cap = LedgerConfig::default().agent_month_cap_micro_usd;
    let (events, launched) = run("spent", cap - START_ROOM_MICRO_USD + 1).await;
    assert!(!launched, "the agent was never launched");
    assert_eq!(
        kinds(&events),
        ["run.queued", "run.started", "run.failed"],
        "no model.request"
    );
    let EventBody::RunFailed(failed) = &events[2].body else {
        panic!("expected run.failed");
    };
    assert_eq!(failed.reason, FailureReason::BudgetHardCap);
    assert!(
        failed.message.contains("monthly spend cap"),
        "{}",
        failed.message
    );
}
