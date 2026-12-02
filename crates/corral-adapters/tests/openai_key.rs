//! GPT on an OpenAI API key (M5 item 3, decided 2026-12-01: Corral's own loop over the
//! Responses API in place of OpenAI's Agents API; TP-GPTKEY-01, 02). Every request is capped
//! before it's sent and stores nothing at OpenAI. OpenAI reports usage as tokens with no cost,
//! so they're billed at the model's list price. Cassettes only (AGENTS.md rule 7).

use corral_adapters::cassette::{Cassette, CassetteTransport};
use corral_adapters::catalog::{GPT_MODEL, default_model, model_choice, models};
use corral_adapters::responses::{ResponsesConfig, ResponsesDriver};
use corral_core::budget::Price;
use corral_core::clock::ManualClock;
use corral_core::event::*;
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{EventLog, LogError, RunRequest, Supervisor, SupervisorConfig};
use corral_secrets::{MemoryStore, Provider, Secret, SecretStore};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const KEY: &str = "sk-proj-Q7v2LmN9pRt4sWx8yZa3bCd5eFg6hJk1"; // gitleaks:allow (made-up test key)

/// A standard-tier price from OpenAI's pricing page (checked 2026-12-01): from 272,001 prompt
/// tokens, every token of the request pays double for input and one and a half times for output.
const fn openai(input: u64, output: u64) -> Price {
    Price::per_million_tokens(input, output).with_long_prompt(272_001, input * 2, output * 3 / 2)
}

// ---- TP-GPTKEY-01: the models -----------------------------------------------------------------

#[test]
fn tp_gptkey_01_gpt_s_models_on_a_key_at_their_list_price_default_first() {
    assert_eq!(GPT_MODEL, "gpt-6.2-sol");
    assert_eq!(default_model(Provider::OpenAi), Some(GPT_MODEL));
    let listed: Vec<(&str, Price)> = models(Provider::OpenAi)
        .iter()
        .map(|m| (m.id, m.price))
        .collect();
    assert_eq!(
        listed,
        [
            ("gpt-6.2-sol", openai(2_000_000, 10_000_000)),
            ("gpt-6.2-astra", openai(8_000_000, 40_000_000)),
            ("gpt-6.1-terra", openai(1_000_000, 5_000_000)),
            ("gpt-6-luna", openai(100_000, 500_000)),
        ]
    );
    assert_eq!(
        model_choice(Provider::OpenAi, "gpt-6.2-astra").map(|m| m.name),
        Some("GPT-6.2 Astra")
    );
}

// ---- TP-GPTKEY-02: the client -----------------------------------------------------------------

#[test]
fn tp_gptkey_02_the_client_is_openai_s_responses_endpoint_on_the_key() {
    let config = ResponsesConfig::openai(GPT_MODEL);
    assert_eq!(config.provider, Provider::OpenAi);
    assert_eq!(config.url(), "https://api.openai.com/v1/responses");
    assert_eq!(config.price, openai(2_000_000, 10_000_000));
    let body = config.request_body_limited("hi", 100);
    assert_eq!(body["store"], false, "nothing kept at OpenAI");
    assert_eq!(
        body["max_output_tokens"], 100,
        "the cap's limit is sent on a key"
    );
    assert_eq!(body["input"], "hi");
}

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("log lock").push(event.clone());
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn tp_gptkey_02_a_run_on_the_key_streams_and_bills_its_tokens() {
    let cassette = Cassette::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cassettes/openai/text-ok.json"),
    )
    .expect("cassette loads");
    let keys = MemoryStore::default();
    keys.set(Provider::OpenAi, &Secret::new(KEY).expect("key"))
        .expect("store");
    let transport = Arc::new(CassetteTransport::new(cassette, 4096));
    let driver = ResponsesDriver::new(
        transport.clone(),
        Arc::new(keys),
        ResponsesConfig::openai(GPT_MODEL),
    );
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::new(
        SupervisorConfig::default(),
        Arc::new(driver),
        log.clone(),
        Arc::new(ManualClock::at(1_000)),
    );
    sup.deploy(RunRequest {
        run_id: RunId::from("r1"),
        agent_id: AgentId::from("gpt"),
        session_id: SessionId::from("s1"),
        prompt: "Say hello.".into(),
    })
    .expect("deploy");
    tokio::time::timeout(Duration::from_secs(600), sup.wait_idle())
        .await
        .expect("the run ends");
    let events = log.0.lock().expect("log lock").clone();
    let last = events.last().cloned().expect("events");
    assert!(
        matches!(last.body, EventBody::RunCompleted(_)),
        "{:?}",
        last.kind()
    );
    let usage = events
        .iter()
        .find_map(|e| {
            let EventBody::UsageReported(u) = &e.body else {
                return None;
            };
            Some(u.clone())
        })
        .expect("usage.reported");
    // 1,000 × $2/M + 200 × $10/M = 2,000 + 2,000 micro-USD.
    assert_eq!(usage.cost_micro_usd, 4_000);
    let seen = transport.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].url, "https://api.openai.com/v1/responses");
    assert_eq!(
        seen[0].bearer_last4, "hJk1",
        "the OpenAI key, as a bearer token"
    );
    assert_eq!(seen[0].body["model"], GPT_MODEL);
    assert_eq!(seen[0].body["store"], false);
}
