//! Muse Spark on the Meta Model API (M5 item 2; TP-META-01..05). Meta serves the OpenAI
//! Responses protocol at `https://api.meta.ai/v1`, so Muse Spark runs on Corral's Responses
//! client with Meta's address, key and prices. Meta reports usage as tokens with no billed cost,
//! so Corral bills the tokens at the model's list price, never less. Cassettes only (AGENTS.md
//! rule 7).

use corral_adapters::cassette::{Cassette, CassetteTransport};
use corral_adapters::catalog::{MUSE_MODEL, default_model, model_choice, models};
use corral_adapters::responses::{ResponsesConfig, ResponsesDriver};
use corral_adapters::transport::BoxFuture;
use corral_adapters::verify::{KeyCheck, ModelsProbe, check_key};
use corral_core::budget::Price;
use corral_core::clock::ManualClock;
use corral_core::event::*;
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{EventLog, LogError, RunRequest, Supervisor, SupervisorConfig};
use corral_secrets::{MemoryStore, Provider, Secret, SecretStore};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const KEY: &str = "mma-Q7v2LmN9pRt4sWx8yZa3bCd5eFg6hJk1"; // gitleaks:allow (made-up test key)

/// Muse Spark's list price: $1.25 per million input tokens, $4.25 per million output tokens
/// (Meta Model API, checked December 2026). The contributor tier, cheaper because Meta trains on
/// what's sent, isn't offered.
const MUSE_PRICE: Price = Price::per_million_tokens(1_250_000, 4_250_000);

// ---- TP-META-01: the catalog ------------------------------------------------------------------

#[test]
fn tp_meta_01_muse_spark_s_models_at_their_list_price_newest_first() {
    assert_eq!(MUSE_MODEL, "muse-spark-1.3");
    assert_eq!(default_model(Provider::Meta), Some(MUSE_MODEL));
    let ids: Vec<&str> = models(Provider::Meta).iter().map(|m| m.id).collect();
    assert_eq!(ids, ["muse-spark-1.3", "muse-spark-1.2", "muse-spark-1.1"]);
    for id in ids {
        assert_eq!(
            model_choice(Provider::Meta, id).map(|m| m.price),
            Some(MUSE_PRICE),
            "{id}"
        );
    }
    assert!(
        model_choice(Provider::Meta, "muse-spark-1.3-contributor").is_none(),
        "the tier Meta trains on isn't offered"
    );
}

// ---- TP-META-02: the client -------------------------------------------------------------------

#[test]
fn tp_meta_02_the_client_is_meta_s_responses_endpoint_on_its_key() {
    let config = ResponsesConfig::meta(MUSE_MODEL);
    assert_eq!(config.provider, Provider::Meta);
    assert_eq!(config.url(), "https://api.meta.ai/v1/responses");
    assert_eq!(config.price, MUSE_PRICE);
    assert_eq!(config.model, MUSE_MODEL);
}

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("log lock").push(event.clone());
        Ok(())
    }
}

struct Harness {
    log: Arc<MemLog>,
    transport: Arc<CassetteTransport>,
}

async fn run(name: &str, key: Option<&str>) -> Harness {
    let cassette = Cassette::load(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/cassettes/meta")
            .join(name),
    )
    .expect("cassette loads");
    let keys = MemoryStore::default();
    if let Some(key) = key {
        keys.set(Provider::Meta, &Secret::new(key).expect("valid key"))
            .expect("store");
    }
    let transport = Arc::new(CassetteTransport::new(cassette, 4096));
    let driver = ResponsesDriver::new(
        transport.clone(),
        Arc::new(keys),
        ResponsesConfig::meta(MUSE_MODEL),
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
        agent_id: AgentId::from("muse-spark"),
        session_id: SessionId::from("s1"),
        prompt: "Say hello.".into(),
    })
    .expect("deploy");
    tokio::time::timeout(Duration::from_secs(600), sup.wait_idle())
        .await
        .expect("the run must end");
    Harness { log, transport }
}

impl Harness {
    fn events(&self) -> Vec<Event> {
        self.log.0.lock().expect("log lock").clone()
    }
}

#[tokio::test(start_paused = true)]
async fn tp_meta_02_an_answer_streams_and_completes() {
    let h = run("text-ok.json", Some(KEY)).await;
    let said: String = h
        .events()
        .iter()
        .filter_map(|e| {
            let EventBody::ModelDelta(d) = &e.body else {
                return None;
            };
            Some(d.text.clone())
        })
        .collect();
    assert_eq!(said, "Hello from Muse Spark.");
    let last = h.events().last().cloned().expect("events");
    assert!(
        matches!(last.body, EventBody::RunCompleted(_)),
        "{:?}",
        last.kind()
    );
    let seen = h.transport.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].url, "https://api.meta.ai/v1/responses");
    assert_eq!(
        seen[0].bearer_last4, "hJk1",
        "Meta's key, as a bearer token"
    );
    assert_eq!(seen[0].body["model"], MUSE_MODEL);
    assert_eq!(seen[0].body["store"], false, "nothing kept at Meta");
    assert!(seen[0].body.get("tools").is_none());
}

#[tokio::test(start_paused = true)]
async fn tp_meta_03_usage_without_a_cost_is_billed_by_tokens_at_the_list_price() {
    let h = run("text-ok.json", Some(KEY)).await;
    let usage = h
        .events()
        .into_iter()
        .find_map(|e| {
            let EventBody::UsageReported(u) = e.body else {
                return None;
            };
            Some(u)
        })
        .expect("usage.reported");
    assert_eq!((usage.input_tokens, usage.output_tokens), (1_000, 200));
    // 1,000 × $1.25/M + 200 × $4.25/M = 1,250 + 850 micro-USD.
    assert_eq!(usage.cost_micro_usd, 2_100);
}

#[tokio::test(start_paused = true)]
async fn tp_meta_02_without_a_key_nothing_is_sent() {
    let h = run("text-ok.json", None).await;
    assert!(h.transport.seen().is_empty());
    let last = h.events().last().cloned().expect("events");
    let EventBody::RunFailed(failed) = last.body else {
        panic!("expected run.failed");
    };
    assert!(failed.message.contains("Meta"), "{}", failed.message);
}

// ---- TP-META-04: the key check ----------------------------------------------------------------

/// Each GET's address and headers.
type Gets = Mutex<Vec<(String, Vec<(&'static str, String)>)>>;

struct Probe(Gets);

impl ModelsProbe for Probe {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&'static str, String)],
    ) -> BoxFuture<'a, Result<u16, String>> {
        self.0
            .lock()
            .expect("lock")
            .push((url.to_owned(), headers.to_vec()));
        Box::pin(async { Ok(200) })
    }
}

#[tokio::test]
async fn tp_meta_04_a_meta_key_is_checked_against_its_model_list() {
    let probe = Probe(Mutex::new(Vec::new()));
    let checked = check_key(&probe, Provider::Meta, &Secret::new(KEY).expect("key")).await;
    assert_eq!(checked, Ok(KeyCheck::Accepted));
    let seen = probe.0.lock().expect("lock").clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "https://api.meta.ai/v1/models");
    assert_eq!(seen[0].1, [("authorization", format!("Bearer {KEY}"))]);
}
