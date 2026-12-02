//! Claude Code stopped mid-task on spend (TP-ACP-19; decided 2026-12-01). Its adapter reports the
//! session's running cost while it works (`usage_update`). As soon as that crosses the run's cap,
//! the agent's monthly cap or the cap for all agents, Corral cancels the turn, counts what it
//! spent, and fails the run with `budget_hard_cap`. Only for an agent that bills by the token
//! (`with_reported_cost`).
#![cfg(all(unix, feature = "test-support"))]

use corral_adapters::acp::{AcpDriver, AgentCommand};
use corral_core::budget::{BudgetConfig, LedgerConfig, LocalMonths, SpendLedger};
use corral_core::clock::ManualClock;
use corral_core::event::{Event, EventBody, FailureReason};
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{EventLog, LogError, RunRequest, Supervisor, SupervisorConfig};
use std::path::PathBuf;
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

fn command(name: &str) -> AgentCommand {
    let dir =
        std::env::temp_dir().join(format!("corral-acp-running-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("folder");
    AgentCommand {
        program: PathBuf::from(env!("CARGO_BIN_EXE_corral-fake-acp-agent")),
        args: Vec::new(),
        cwd: std::fs::canonicalize(&dir).expect("canonical"),
        mapped: Vec::new(),
    }
}

async fn run(name: &str, run_cap: u64, driver: AcpDriver) -> (Vec<Event>, Arc<SpendLedger>) {
    let ledger = Arc::new(SpendLedger::new(
        LedgerConfig::default(),
        LocalMonths::fixed(0).expect("utc"),
    ));
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::with_ledger(
        SupervisorConfig::default(),
        BudgetConfig {
            per_run_cap_micro_usd: run_cap,
        },
        Arc::clone(&ledger),
        Arc::new(driver),
        log.clone(),
        Arc::new(ManualClock::at(NOW)),
    );
    sup.deploy(RunRequest {
        run_id: RunId::from(name),
        agent_id: AgentId::from("claude-code"),
        session_id: SessionId::from("s1"),
        prompt: "spendmore".into(),
    })
    .expect("deploy");
    tokio::time::timeout(Duration::from_secs(20), sup.wait_idle())
        .await
        .expect("the run ends");
    let events = log.0.lock().expect("log").clone();
    (events, ledger)
}

#[tokio::test]
async fn tp_acp_19_crossing_the_run_s_cap_mid_task_stops_it_and_counts_the_spend() {
    // $0.025 a run: the agent reports $0.01, $0.02, then $0.03, which crosses it.
    let (events, ledger) = run(
        "over",
        25_000,
        AcpDriver::new(command("over")).with_reported_cost(),
    )
    .await;
    let kinds: Vec<&str> = events.iter().map(|e| e.kind().as_str()).collect();
    let usage = events
        .iter()
        .find_map(|e| {
            let EventBody::UsageReported(u) = &e.body else {
                return None;
            };
            Some(u.cost_micro_usd)
        })
        .expect("usage.reported");
    assert_eq!(usage, 30_000, "what it spent before it was stopped");
    let EventBody::RunFailed(failed) = &events.last().expect("events").body else {
        panic!("expected run.failed: {kinds:?}");
    };
    assert_eq!(failed.reason, FailureReason::BudgetHardCap);
    assert!(failed.message.contains("$0.0250"), "{}", failed.message);
    assert_eq!(
        ledger.spent(&AgentId::from("claude-code"), NOW),
        30_000,
        "it counts toward the month"
    );
}

#[tokio::test]
async fn tp_acp_19_under_the_caps_it_keeps_working() {
    // $0.25 a run: $0.03 is well under, so the turn waits on until it's stopped.
    let driver = AcpDriver::new(command("under")).with_reported_cost();
    let ledger = Arc::new(SpendLedger::new(
        LedgerConfig::default(),
        LocalMonths::fixed(0).expect("utc"),
    ));
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::with_ledger(
        SupervisorConfig::default(),
        BudgetConfig {
            per_run_cap_micro_usd: 250_000,
        },
        ledger,
        Arc::new(driver),
        log.clone(),
        Arc::new(ManualClock::at(NOW)),
    );
    sup.deploy(RunRequest {
        run_id: RunId::from("under"),
        agent_id: AgentId::from("claude-code"),
        session_id: SessionId::from("s1"),
        prompt: "spendmore".into(),
    })
    .expect("deploy");
    // Its three costs and its text arrive; nothing ends the run.
    for _ in 0..100 {
        let said = log
            .0
            .lock()
            .expect("log")
            .iter()
            .any(|e| matches!(&e.body, EventBody::ModelDelta(d) if d.text == "Spending"));
        if said {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ended = log.0.lock().expect("log").iter().any(|e| {
        matches!(
            e.body,
            EventBody::RunFailed(_) | EventBody::RunCompleted(_) | EventBody::RunCancelled(_)
        )
    });
    assert!(!ended, "still working");
    sup.cancel(&RunId::from("under")).await.expect("stop");
    tokio::time::timeout(Duration::from_secs(20), sup.wait_idle())
        .await
        .expect("stops");
}

#[tokio::test]
async fn tp_acp_19_an_agent_on_a_subscription_isn_t_stopped_on_its_reported_cost() {
    // Without `with_reported_cost` the cost doesn't count, so it doesn't stop the run either.
    let (events, _) = {
        let driver = AcpDriver::new(command("plan"));
        let ledger = Arc::new(SpendLedger::new(
            LedgerConfig::default(),
            LocalMonths::fixed(0).expect("utc"),
        ));
        let log = Arc::new(MemLog::default());
        let sup = Supervisor::with_ledger(
            SupervisorConfig::default(),
            BudgetConfig {
                per_run_cap_micro_usd: 25_000,
            },
            Arc::clone(&ledger),
            Arc::new(driver),
            log.clone(),
            Arc::new(ManualClock::at(NOW)),
        );
        sup.deploy(RunRequest {
            run_id: RunId::from("plan"),
            agent_id: AgentId::from("claude-code"),
            session_id: SessionId::from("s1"),
            prompt: "spendmore".into(),
        })
        .expect("deploy");
        tokio::time::sleep(Duration::from_millis(500)).await;
        sup.cancel(&RunId::from("plan")).await.expect("stop");
        tokio::time::timeout(Duration::from_secs(20), sup.wait_idle())
            .await
            .expect("stops");
        let events = log.0.lock().expect("log").clone();
        (events, ledger)
    };
    assert!(
        !events
            .iter()
            .any(|e| matches!(&e.body, EventBody::RunFailed(f) if f.reason == FailureReason::BudgetHardCap)),
        "cancelled by the user, not stopped on spend"
    );
}
