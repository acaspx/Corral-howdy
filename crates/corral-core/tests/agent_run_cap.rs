//! An agent's own per-run cap (M5 item 5, TP-CUS-04): a custom agent's manifest can set a lower
//! cap for each of its runs. It only ever lowers the supervisor's cap: a higher one changes
//! nothing, and other agents keep the supervisor's.

use corral_core::budget::{BudgetConfig, BudgetError, Price, RequestEstimate};
use corral_core::clock::ManualClock;
use corral_core::event::*;
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    CancelToken, EventLog, EventSink, LogError, RunDriver, RunFuture, RunRequest, Supervisor,
    SupervisorConfig, SupervisorError,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("lock").push(event.clone());
        Ok(())
    }
}

/// Each run's agent and the cap a refusal named (0: admitted).
type Seen = Arc<Mutex<Vec<(String, u64)>>>;

/// Asks for one request of 1,000 input tokens (2,000 µ$ before any answer) and keeps the cap a
/// refusal names, or 0 when it's admitted.
struct Asks(Seen);

impl RunDriver for Asks {
    fn run(&self, request: RunRequest, sink: EventSink, _cancel: CancelToken) -> RunFuture {
        let seen = Arc::clone(&self.0);
        Box::pin(async move {
            let estimate = RequestEstimate {
                price: Price::per_million_tokens(2_000_000, 6_000_000),
                input_tokens: 1_000,
                tool_fees_micro_usd: 0,
                max_output_tokens: 16_384,
            };
            let model = ModelRequest {
                provider: "test".into(),
                model: "test-model".into(),
            };
            let cap = match sink.request_model(model, &estimate) {
                Ok(_) => 0,
                Err(SupervisorError::Budget(BudgetError::OverCap { cap_micro_usd, .. })) => {
                    cap_micro_usd
                }
                Err(other) => panic!("unexpected refusal: {other}"),
            };
            seen.lock()
                .expect("lock")
                .push((request.agent_id.to_string(), cap));
            // Ending it either way; a refused request has already failed the run.
            let _ = sink.emit(EventBody::RunCompleted(RunCompleted { summary: None }));
        })
    }
}

fn supervisor() -> (Supervisor, Seen) {
    let seen = Arc::default();
    let sup = Supervisor::with_budget(
        SupervisorConfig::default(),
        BudgetConfig {
            per_run_cap_micro_usd: 250_000,
        },
        Arc::new(Asks(Arc::clone(&seen))),
        Arc::new(MemLog::default()),
        Arc::new(ManualClock::at(1_000)),
    );
    (sup, seen)
}

async fn run(sup: &Supervisor, run: &str, agent: &str) {
    sup.deploy(RunRequest {
        run_id: RunId::from(run),
        agent_id: AgentId::from(agent),
        session_id: SessionId::from("s1"),
        prompt: "a task".into(),
    })
    .expect("deploy");
    tokio::time::timeout(Duration::from_secs(10), sup.wait_idle())
        .await
        .expect("ends");
}

#[tokio::test(start_paused = true)]
async fn tp_cus_04_an_agent_s_own_run_cap_applies_to_its_runs_only() {
    let (sup, seen) = supervisor();
    sup.set_run_cap(&AgentId::from("custom-scout"), Some(1_000));
    run(&sup, "r1", "custom-scout").await;
    run(&sup, "r2", "grok").await;
    assert_eq!(
        *seen.lock().expect("lock"),
        [("custom-scout".to_owned(), 1_000), ("grok".to_owned(), 0)]
    );
}

#[tokio::test(start_paused = true)]
async fn tp_cus_04_an_agent_s_run_cap_never_raises_the_supervisor_s() {
    let (sup, seen) = supervisor();
    sup.set_run_cap(&AgentId::from("custom-scout"), Some(10_000_000));
    // The supervisor's own cap is $0.25: a request it can't fit is refused at $0.25.
    sup.set_run_cap(&AgentId::from("custom-scout"), Some(1_000));
    sup.set_run_cap(&AgentId::from("custom-scout"), None);
    run(&sup, "r1", "custom-scout").await;
    sup.set_run_cap(&AgentId::from("custom-wide"), Some(10_000_000));
    run(&sup, "r2", "custom-wide").await;
    assert_eq!(
        *seen.lock().expect("lock"),
        [
            ("custom-scout".to_owned(), 0),
            ("custom-wide".to_owned(), 0)
        ],
        "None goes back to the supervisor's cap, and a higher cap admits nothing more"
    );
}

#[test]
fn tp_cus_04_the_cap_a_run_gets() {
    let (sup, _) = supervisor();
    let scout = AgentId::from("custom-scout");
    assert_eq!(sup.run_cap(&scout), 250_000);
    sup.set_run_cap(&scout, Some(1_000));
    assert_eq!(sup.run_cap(&scout), 1_000);
    sup.set_run_cap(&scout, Some(10_000_000));
    assert_eq!(sup.run_cap(&scout), 250_000);
    sup.set_run_cap(&scout, None);
    assert_eq!(sup.run_cap(&scout), 250_000);
}
