//! A turn's running spend against the caps (TP-BUD-10; decided 2026-12-01). An agent that reports
//! what its turn has cost so far while it works (Claude Code's adapter) can be stopped as soon as
//! that crosses its run's cap, its monthly cap or the cap for all agents. The core decides
//! whether it has crossed; asking changes nothing: no event, no hold, no spend.

use corral_core::budget::{
    BudgetConfig, BudgetError, LedgerConfig, LocalMonths, MonthlyCap, SpendLedger,
};
use corral_core::clock::ManualClock;
use corral_core::event::*;
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    CancelToken, EventLog, EventSink, LogError, RunDriver, RunFuture, RunRequest, Supervisor,
    SupervisorConfig,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NOW: u64 = 1_794_744_000_000;

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("lock").push(event.clone());
        Ok(())
    }
}

/// What the core said for each running total.
type Verdicts = Arc<Mutex<Vec<Option<BudgetError>>>>;

/// Asks about each of `running`, then completes.
struct Asks {
    running: Vec<u64>,
    verdicts: Verdicts,
}

impl RunDriver for Asks {
    fn run(&self, _request: RunRequest, sink: EventSink, _cancel: CancelToken) -> RunFuture {
        let (running, verdicts) = (self.running.clone(), Arc::clone(&self.verdicts));
        Box::pin(async move {
            for total in running {
                let verdict = sink.spend_over_caps(total).expect("asked");
                verdicts.lock().expect("lock").push(verdict);
            }
            sink.emit(EventBody::RunCompleted(RunCompleted { summary: None }))
                .expect("completed");
        })
    }
}

struct World {
    log: Arc<MemLog>,
    ledger: Arc<SpendLedger>,
    verdicts: Verdicts,
}

async fn ask(run_cap: u64, seed: &[(&str, u64)], running: &[u64]) -> World {
    let ledger = Arc::new(SpendLedger::new(
        LedgerConfig::default(),
        LocalMonths::fixed(0).expect("utc"),
    ));
    for (agent, spent) in seed {
        ledger.seed(&AgentId::from(*agent), NOW, *spent);
    }
    let verdicts: Verdicts = Arc::default();
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::with_ledger(
        SupervisorConfig::default(),
        BudgetConfig {
            per_run_cap_micro_usd: run_cap,
        },
        Arc::clone(&ledger),
        Arc::new(Asks {
            running: running.to_vec(),
            verdicts: Arc::clone(&verdicts),
        }),
        log.clone(),
        Arc::new(ManualClock::at(NOW)),
    );
    sup.deploy(RunRequest {
        run_id: RunId::from("r1"),
        agent_id: AgentId::from("claude-code"),
        session_id: SessionId::from("s1"),
        prompt: "a task".into(),
    })
    .expect("deploy");
    tokio::time::timeout(Duration::from_secs(10), sup.wait_idle())
        .await
        .expect("ends");
    World {
        log,
        ledger,
        verdicts,
    }
}

#[tokio::test(start_paused = true)]
async fn tp_bud_10_under_every_cap_is_nothing_and_asking_changes_nothing() {
    let w = ask(250_000, &[], &[10_000, 250_000]).await;
    assert_eq!(
        *w.verdicts.lock().expect("lock"),
        [None, None],
        "reaching a cap isn't crossing it"
    );
    let kinds: Vec<&str> = w
        .log
        .0
        .lock()
        .expect("lock")
        .iter()
        .map(|e| e.kind().as_str())
        .collect();
    assert_eq!(kinds, ["run.queued", "run.started", "run.completed"]);
    assert_eq!(w.ledger.committed(&AgentId::from("claude-code"), NOW), 0);
}

#[tokio::test(start_paused = true)]
async fn tp_bud_10_crossing_the_run_s_cap_says_so() {
    let w = ask(25_000, &[], &[25_001]).await;
    assert!(matches!(
        w.verdicts.lock().expect("lock")[0],
        Some(BudgetError::OverCap {
            cap_micro_usd: 25_000,
            committed_micro_usd: 25_001,
            ..
        })
    ));
}

#[tokio::test(start_paused = true)]
async fn tp_bud_10_crossing_the_agent_s_month_says_so() {
    let cap = LedgerConfig::default().agent_month_cap_micro_usd;
    let w = ask(250_000, &[("claude-code", cap - 5_000)], &[4_000, 6_000]).await;
    let verdicts = w.verdicts.lock().expect("lock");
    assert_eq!(verdicts[0], None);
    assert!(matches!(
        verdicts[1],
        Some(BudgetError::OverMonth {
            cap: MonthlyCap::Agent,
            ..
        })
    ));
}

#[tokio::test(start_paused = true)]
async fn tp_bud_10_crossing_the_all_agents_cap_says_so() {
    let config = LedgerConfig::default();
    let all = config.global_month_cap_micro_usd;
    let per = config.agent_month_cap_micro_usd;
    // Others spent all but $0.01 of the cap for all agents, each under its own cap.
    let mut seed = Vec::new();
    let mut left = all - 10_000;
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    for name in names {
        if left == 0 {
            break;
        }
        let spend = left.min(per);
        seed.push((name, spend));
        left -= spend;
    }
    let w = ask(250_000, &seed, &[10_001]).await;
    assert!(matches!(
        w.verdicts.lock().expect("lock")[0],
        Some(BudgetError::OverMonth {
            cap: MonthlyCap::All,
            ..
        })
    ));
}
