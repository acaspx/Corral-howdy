//! What a custom agent needs from the adapters (M5 item 5; TP-CUS-01..03): its persona sent as
//! the model's instructions (the Responses API's `instructions`, the Messages API's `system`)
//! and counted in each request's estimate, so the budget holds; and a router that sends the
//! agents it has no driver of its own for to one fallback driver, the custom agents'.

use corral_adapters::catalog::AgentRouter;
use corral_adapters::messages::{MessagesConfig, MessagesConversation};
use corral_adapters::responses::{Conversation, ResponsesConfig};
use corral_core::clock::ManualClock;
use corral_core::event::*;
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    CancelToken, EventLog, EventSink, LogError, RunDriver, RunFuture, RunRequest, Supervisor,
    SupervisorConfig,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PERSONA: &str = "You research topics and return cited summaries.";

// ---- TP-CUS-01: the persona over the Responses API ----------------------------------------

#[test]
fn tp_cus_01_the_persona_is_the_responses_request_s_instructions() {
    let plain = ResponsesConfig::xai("grok-4");
    let with = ResponsesConfig {
        instructions: Some(PERSONA.into()),
        ..ResponsesConfig::xai("grok-4")
    };
    assert_eq!(
        with.request_body_limited("hi", 100)["instructions"],
        PERSONA
    );
    let conversation = Conversation::new("hi");
    assert_eq!(
        with.turn_body(&conversation, &[], 100)["instructions"],
        PERSONA
    );
    assert!(
        plain
            .request_body_limited("hi", 100)
            .get("instructions")
            .is_none()
    );
    assert!(
        plain
            .turn_body(&conversation, &[], 100)
            .get("instructions")
            .is_none()
    );
    assert!(
        with.estimate("hi").input_tokens > plain.estimate("hi").input_tokens,
        "the persona counts as input"
    );
    assert!(
        with.turn_estimate(&conversation, &[]).input_tokens
            > plain.turn_estimate(&conversation, &[]).input_tokens
    );
}

// ---- TP-CUS-02: the persona over the Messages API -----------------------------------------

#[test]
fn tp_cus_02_the_persona_is_the_messages_request_s_system_prompt() {
    let plain = MessagesConfig::anthropic("claude-test");
    let with = MessagesConfig {
        system: Some(PERSONA.into()),
        ..MessagesConfig::anthropic("claude-test")
    };
    assert_eq!(with.request_body_limited("hi", 100)["system"], PERSONA);
    let conversation = MessagesConversation::new("hi");
    assert_eq!(with.turn_body(&conversation, &[], 100)["system"], PERSONA);
    assert!(
        plain
            .request_body_limited("hi", 100)
            .get("system")
            .is_none()
    );
    assert!(
        plain
            .turn_body(&conversation, &[], 100)
            .get("system")
            .is_none()
    );
    assert!(with.estimate("hi").input_tokens > plain.estimate("hi").input_tokens);
    assert!(
        with.turn_estimate(&conversation, &[]).input_tokens
            > plain.turn_estimate(&conversation, &[]).input_tokens
    );
}

// ---- TP-CUS-03: the router's fallback -----------------------------------------------------

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("lock").push(event.clone());
        Ok(())
    }
}

/// Completes with a summary naming itself and the agent, and pauses when told to.
struct Named(&'static str, bool);

impl RunDriver for Named {
    fn run(&self, request: RunRequest, sink: EventSink, _cancel: CancelToken) -> RunFuture {
        let name = self.0;
        Box::pin(async move {
            sink.emit(EventBody::RunCompleted(RunCompleted {
                summary: Some(format!("{name} ran {}", request.agent_id)),
            }))
            .expect("completed");
        })
    }

    fn pauses(&self, _agent: &AgentId) -> bool {
        self.1
    }
}

async fn last_event(router: AgentRouter, agent: &str) -> Event {
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::new(
        SupervisorConfig::default(),
        Arc::new(router),
        log.clone(),
        Arc::new(ManualClock::at(1_000)),
    );
    sup.deploy(RunRequest {
        run_id: RunId::from("r1"),
        agent_id: AgentId::from(agent),
        session_id: SessionId::from("s1"),
        prompt: "hi".into(),
    })
    .expect("deploy");
    tokio::time::timeout(Duration::from_secs(10), sup.wait_idle())
        .await
        .expect("ends");
    let last = log.0.lock().expect("lock").last().cloned();
    last.expect("events")
}

fn router() -> AgentRouter {
    let drivers: HashMap<AgentId, Arc<dyn RunDriver>> = HashMap::from([(
        AgentId::from("grok"),
        Arc::new(Named("xai", false)) as Arc<dyn RunDriver>,
    )]);
    AgentRouter::new(drivers).with_fallback(Arc::new(Named("custom", true)))
}

#[tokio::test(start_paused = true)]
async fn tp_cus_03_an_agent_without_its_own_driver_runs_on_the_fallback() {
    let EventBody::RunCompleted(done) = last_event(router(), "custom-scout").await.body else {
        panic!("expected run.completed");
    };
    assert_eq!(done.summary.as_deref(), Some("custom ran custom-scout"));
    let EventBody::RunCompleted(done) = last_event(router(), "grok").await.body else {
        panic!("expected run.completed");
    };
    assert_eq!(
        done.summary.as_deref(),
        Some("xai ran grok"),
        "its own driver first"
    );
}

#[test]
fn tp_cus_03_pausing_follows_the_driver_that_runs_it() {
    let router = router();
    assert!(router.pauses(&AgentId::from("custom-scout")));
    assert!(!router.pauses(&AgentId::from("grok")));
}
