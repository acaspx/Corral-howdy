//! A turn the meter can't price ahead (TP-BUD-09; decided 2026-12-01): an agent that runs its
//! own model calls and reports what it spent when its turn ends (ACP, Claude Code) can't have
//! each request admitted. Before such a turn starts, the core checks there's at least the
//! driver's reserve left under the run's cap and both monthly caps, and logs `model.request`.
//! Without the room, the run fails `budget_hard_cap` and nothing starts. What the turn spends
//! is counted when it's reported, as before.

use corral_core::budget::MonthlyCap;
use corral_core::budget::{BudgetConfig, BudgetError, LedgerConfig, LocalMonths, SpendLedger};
use corral_core::clock::ManualClock;
use corral_core::event::*;
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    CancelToken, EventLog, EventSink, LogError, RunDriver, RunFuture, RunRequest, Supervisor,
    SupervisorConfig, SupervisorError,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const RESERVE: u64 = 10_000;
const NOW: u64 = 1_794_744_000_000;

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("lock").push(event.clone());
        Ok(())
    }
}

/// Answers of `begin_unmetered_turn`, by run.
type Answers = Arc<Mutex<Vec<Result<(), SupervisorError>>>>;

/// Begins one unmetered turn; if it may, reports `cost` and completes.
struct Turn {
    cost: u64,
    answers: Answers,
}

impl RunDriver for Turn {
    fn run(&self, _request: RunRequest, sink: EventSink, _cancel: CancelToken) -> RunFuture {
        let (cost, answers) = (self.cost, Arc::clone(&self.answers));
        Box::pin(async move {
            let model = ModelRequest {
                provider: "acp".into(),
                model: "claude-code".into(),
            };
            let answer = sink.begin_unmetered_turn(model, RESERVE);
            let began = answer.is_ok();
            answers.lock().expect("lock").push(answer);
            if began {
                sink.emit(EventBody::UsageReported(UsageReported {
                    input_tokens: 100,
                    output_tokens: 10,
                    cost_micro_usd: cost,
                }))
                .expect("usage");
                sink.emit(EventBody::RunCompleted(RunCompleted { summary: None }))
                    .expect("completed");
            }
        })
    }
}

struct World {
    sup: Supervisor,
    log: Arc<MemLog>,
    ledger: Arc<SpendLedger>,
    answers: Answers,
}

fn world(run_cap: u64, cost: u64) -> World {
    let ledger = Arc::new(SpendLedger::new(
        LedgerConfig::default(),
        LocalMonths::fixed(0).expect("utc"),
    ));
    let answers: Answers = Arc::default();
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::with_ledger(
        SupervisorConfig::default(),
        BudgetConfig {
            per_run_cap_micro_usd: run_cap,
        },
        Arc::clone(&ledger),
        Arc::new(Turn {
            cost,
            answers: Arc::clone(&answers),
        }),
        log.clone(),
        Arc::new(ManualClock::at(NOW)),
    );
    World {
        sup,
        log,
        ledger,
        answers,
    }
}

async fn run(w: &World, run: &str, agent: &str) -> Vec<&'static str> {
    w.sup
        .deploy(RunRequest {
            run_id: RunId::from(run),
            agent_id: AgentId::from(agent),
            session_id: SessionId::from("s1"),
            prompt: "a task".into(),
        })
        .expect("deploy");
    tokio::time::timeout(Duration::from_secs(10), w.sup.wait_idle())
        .await
        .expect("ends");
    let id = RunId::from(run);
    w.log
        .0
        .lock()
        .expect("lock")
        .iter()
        .filter(|e| e.run_id == id)
        .map(|e| e.kind().as_str())
        .collect()
}

fn failure(w: &World) -> RunFailed {
    let last = w
        .log
        .0
        .lock()
        .expect("lock")
        .last()
        .cloned()
        .expect("events");
    let EventBody::RunFailed(f) = last.body else {
        panic!("expected run.failed, got {:?}", last.kind());
    };
    f
}

#[tokio::test(start_paused = true)]
async fn tp_bud_09_with_room_the_turn_begins_and_its_reported_spend_counts() {
    let w = world(250_000, 12_300);
    let kinds = run(&w, "r1", "claude-code").await;
    assert_eq!(
        kinds,
        [
            "run.queued",
            "run.started",
            "model.request",
            "usage.reported",
            "run.completed"
        ]
    );
    assert_eq!(*w.answers.lock().expect("lock"), [Ok(())]);
    assert_eq!(
        w.ledger.spent(&AgentId::from("claude-code"), NOW),
        12_300,
        "the reported cost, not the reserve"
    );
    assert_eq!(
        w.ledger.committed(&AgentId::from("claude-code"), NOW),
        12_300,
        "nothing left held"
    );
}

#[tokio::test(start_paused = true)]
async fn tp_bud_09_a_spent_month_stops_the_turn_before_it_starts() {
    let w = world(250_000, 0);
    let agent = AgentId::from("claude-code");
    let cap = w.ledger.agent_cap(&agent);
    w.ledger.seed(&agent, NOW, cap - RESERVE + 1);
    let kinds = run(&w, "r1", "claude-code").await;
    assert_eq!(kinds, ["run.queued", "run.started", "run.failed"]);
    assert!(matches!(
        w.answers.lock().expect("lock")[0],
        Err(SupervisorError::Budget(BudgetError::OverMonth {
            cap: MonthlyCap::Agent,
            ..
        }))
    ));
    let f = failure(&w);
    assert_eq!(f.reason, FailureReason::BudgetHardCap);
    assert!(f.message.contains("monthly spend cap"), "{}", f.message);
}

#[tokio::test(start_paused = true)]
async fn tp_bud_09_the_all_agents_cap_counts_too() {
    let w = world(250_000, 0);
    let all = w.ledger.config().global_month_cap_micro_usd;
    // Other agents spent it all, each under its own cap.
    let per_agent = w.ledger.agent_cap(&AgentId::from("x"));
    let mut left = all;
    let mut n = 0;
    while left > 0 {
        let spend = left.min(per_agent);
        w.ledger
            .seed(&AgentId::from(format!("other-{n}")), NOW, spend);
        left -= spend;
        n += 1;
    }
    run(&w, "r1", "claude-code").await;
    assert!(matches!(
        w.answers.lock().expect("lock")[0],
        Err(SupervisorError::Budget(BudgetError::OverMonth {
            cap: MonthlyCap::All,
            ..
        }))
    ));
    assert_eq!(failure(&w).reason, FailureReason::BudgetHardCap);
}

#[tokio::test(start_paused = true)]
async fn tp_bud_09_a_run_cap_below_the_reserve_stops_it_too() {
    let w = world(RESERVE - 1, 0);
    let kinds = run(&w, "r1", "claude-code").await;
    assert!(!kinds.contains(&"model.request"), "{kinds:?}");
    assert!(matches!(
        w.answers.lock().expect("lock")[0],
        Err(SupervisorError::Budget(BudgetError::OverCap { .. }))
    ));
    assert_eq!(failure(&w).reason, FailureReason::BudgetHardCap);
}
