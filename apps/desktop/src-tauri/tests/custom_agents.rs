//! Imported agents in the corral (M5 item 5; TP-CUS-05..08). An imported agent runs exactly as
//! its manifest says: its provider's client with its model, at that model's list price, with
//! its persona; its drop shows while its provider's key is connected; each run is built from
//! the manifest as it is now, and built again once the manifest changes; and its budget's caps
//! apply, failing closed to $0 a month when its monthly cap can't be used.

use corral_adapters::linked::LinkedSettings;
use corral_adapters::manifest::Manifest;
use corral_core::budget::{BudgetConfig, SpendLedger};
use corral_core::clock::ManualClock;
use corral_core::corral_view::AgentCard;
use corral_core::event::*;
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    CancelToken, EventLog, EventSink, LogError, RunDriver, RunFuture, RunRequest, Supervisor,
    SupervisorConfig,
};
use corral_desktop_lib::agent_manifests::{AgentManifests, ImportedAgent};
use corral_desktop_lib::agent_names::AgentNames;
use corral_desktop_lib::corral_state::corral_with_custom;
use corral_desktop_lib::custom_agents::{
    BuildCustom, CustomAgents, CustomClient, apply_limits, custom_cards, custom_client,
};
use corral_secrets::{MemoryMcpSecrets, Provider};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn manifest(provider: &str, model: &str, extra: &str) -> Manifest {
    Manifest::from_toml(&format!(
        "name = \"Scout\"\nadapter = \"native\"\nprovider = \"{provider}\"\nmodel = \"{model}\"\n\
         persona = \"You research topics.\"\n{extra}"
    ))
    .expect("a manifest")
}

fn imported(manifest: Manifest) -> ImportedAgent {
    ImportedAgent {
        agent: "custom-scout".into(),
        manifest,
        folder: PathBuf::from("/nowhere/custom-scout"),
    }
}

// ---- TP-CUS-05: the client a manifest runs on ---------------------------------------------

#[test]
fn tp_cus_05_an_anthropic_agent_runs_on_messages_with_its_model_price_and_persona() {
    let m = manifest(
        "anthropic",
        "claude-haiku-5-5",
        "provider_tools = [\"web_search\"]\n[policy]\nprofile = \"p\"\n[profiles.p]\n\
         rules = [{ class = \"provider_tools\", decision = \"allow\" }]\n",
    );
    let Ok(CustomClient::Messages(config)) = custom_client(&m) else {
        panic!("expected the Messages client");
    };
    assert_eq!(config.model, "claude-haiku-5-5");
    assert_eq!(config.system.as_deref(), Some("You research topics."));
    let haiku = corral_adapters::catalog::model_choice(Provider::Anthropic, "claude-haiku-5-5")
        .expect("in the catalog");
    assert_eq!(config.price, haiku.price, "the model's list price");
    assert!(config.web_search, "its manifest lists web search");
    let Ok(CustomClient::Messages(plain)) =
        custom_client(&manifest("anthropic", "claude-haiku-5-5", ""))
    else {
        panic!("expected the Messages client");
    };
    assert!(
        !plain.web_search,
        "no web search unless the manifest lists it"
    );
}

#[test]
fn tp_cus_05_an_xai_agent_runs_on_responses_with_its_persona() {
    let model = corral_adapters::catalog::GROK_MODEL;
    let Ok(CustomClient::Responses(config)) = custom_client(&manifest("xai", model, "")) else {
        panic!("expected the Responses client");
    };
    assert_eq!(config.model, model);
    assert_eq!(config.instructions.as_deref(), Some("You research topics."));
}

#[test]
fn tp_cus_05_a_model_corral_doesn_t_price_never_runs() {
    let err = custom_client(&manifest("xai", "grok-0-unknown", "")).expect_err("refused");
    assert!(err.contains("grok-0-unknown"), "{err}");
}

// ---- TP-CUS-06: the drop ------------------------------------------------------------------

#[test]
fn tp_cus_06_an_imported_agent_s_drop_shows_while_its_provider_is_connected() {
    let scout = imported(manifest("anthropic", "claude-haiku-5-5", ""));
    let card = AgentCard {
        id: AgentId::from("custom-scout"),
        name: "Scout".into(),
        monogram: "S".into(),
    };
    assert_eq!(
        custom_cards(std::slice::from_ref(&scout), &[Provider::Anthropic]),
        std::slice::from_ref(&card)
    );
    assert!(custom_cards(std::slice::from_ref(&scout), &[Provider::Xai]).is_empty());

    let names = AgentNames::default();
    let agents = corral_with_custom(
        &[Provider::Xai, Provider::Anthropic],
        &LinkedSettings::default(),
        &names,
        &[],
        std::slice::from_ref(&card),
    );
    assert_eq!(
        agents.runnable,
        [
            AgentId::from("grok"),
            AgentId::from("claude"),
            AgentId::from("custom-scout")
        ],
        "after the providers' agents, and it takes tasks"
    );
    assert!(agents.cards.contains(&card));
}

// ---- TP-CUS-07: running one ---------------------------------------------------------------

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("lock").push(event.clone());
        Ok(())
    }
}

/// Completes with the persona it was built with.
struct Says(String);

impl RunDriver for Says {
    fn run(&self, _request: RunRequest, sink: EventSink, _cancel: CancelToken) -> RunFuture {
        let said = self.0.clone();
        Box::pin(async move {
            sink.emit(EventBody::RunCompleted(RunCompleted {
                summary: Some(said),
            }))
            .expect("completed");
        })
    }

    fn pauses(&self, _agent: &AgentId) -> bool {
        true
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-custom-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("clear");
        }
        std::fs::create_dir_all(&path).expect("scratch");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover temp folder only costs disk space.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn import(manifests: &AgentManifests, from: &std::path::Path, persona: &str) {
    let path = from.join("scout.corral-agent.toml");
    std::fs::write(
        &path,
        format!(
            "name = \"Scout\"\nadapter = \"native\"\nprovider = \"anthropic\"\n\
             model = \"claude-haiku-5-5\"\npersona = \"{persona}\"\n"
        ),
    )
    .expect("manifest");
    let preview = manifests.preview(&path, &[]).expect("preview");
    manifests.import(&preview.ticket).expect("import");
}

struct World {
    _scratch: Scratch,
    from: PathBuf,
    manifests: Arc<AgentManifests>,
    builds: Arc<AtomicUsize>,
    driver: Arc<CustomAgents>,
}

fn world() -> World {
    let scratch = Scratch::new();
    let from = scratch.0.join("downloads");
    std::fs::create_dir_all(&from).expect("downloads");
    let manifests = Arc::new(AgentManifests::new(
        scratch.0.join("agents"),
        Arc::new(MemoryMcpSecrets::default()),
    ));
    let builds = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&builds);
    let build: BuildCustom = Arc::new(move |agent: &ImportedAgent| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(Arc::new(Says(agent.manifest.persona.clone())) as Arc<dyn RunDriver>)
    });
    let driver = Arc::new(CustomAgents::new(
        Arc::clone(&manifests),
        build,
        Arc::new(|_: &AgentId| 0),
    ));
    World {
        _scratch: scratch,
        from,
        manifests,
        builds,
        driver,
    }
}

async fn last_event(driver: Arc<CustomAgents>, run: &str, agent: &str) -> Event {
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::new(
        SupervisorConfig::default(),
        driver,
        log.clone(),
        Arc::new(ManualClock::at(1_000)),
    );
    sup.deploy(RunRequest {
        run_id: RunId::from(run),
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

fn summary(event: Event) -> String {
    let EventBody::RunCompleted(done) = event.body else {
        panic!("expected run.completed, got {:?}", event.kind());
    };
    done.summary.expect("a summary")
}

#[tokio::test(start_paused = true)]
async fn tp_cus_07_an_imported_agent_runs_as_its_manifest_says_and_is_built_once() {
    let w = world();
    import(&w.manifests, &w.from, "You research topics.");
    let scout = AgentId::from("custom-scout");
    assert!(
        w.driver.pauses(&scout),
        "its tool loop stops at safe points"
    );
    for run in ["r1", "r2"] {
        let said = summary(last_event(Arc::clone(&w.driver), run, "custom-scout").await);
        assert_eq!(said, "You research topics.");
    }
    assert_eq!(
        w.builds.load(Ordering::SeqCst),
        1,
        "built once while unchanged"
    );
}

#[tokio::test(start_paused = true)]
async fn tp_cus_07_a_changed_manifest_is_built_again_for_the_next_run() {
    let w = world();
    import(&w.manifests, &w.from, "You research topics.");
    summary(last_event(Arc::clone(&w.driver), "r1", "custom-scout").await);
    import(&w.manifests, &w.from, "You write summaries.");
    let said = summary(last_event(Arc::clone(&w.driver), "r2", "custom-scout").await);
    assert_eq!(said, "You write summaries.");
    assert_eq!(w.builds.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn tp_cus_07_a_removed_or_unknown_agent_s_run_fails_with_a_plain_message() {
    let w = world();
    import(&w.manifests, &w.from, "You research topics.");
    w.manifests.remove("custom-scout").expect("removed");
    for agent in ["custom-scout", "custom-nobody", "not-custom"] {
        let event = last_event(Arc::clone(&w.driver), "r1", agent).await;
        let EventBody::RunFailed(failed) = event.body else {
            panic!("expected run.failed for {agent}");
        };
        assert_eq!(failed.reason, FailureReason::Adapter);
        assert!(
            failed.message.contains("isn't in the corral"),
            "{}",
            failed.message
        );
    }
    assert!(!w.driver.pauses(&AgentId::from("custom-scout")));
}

#[tokio::test(start_paused = true)]
async fn tp_cus_07_an_agent_that_can_t_be_built_fails_its_run_and_says_why() {
    let w = world();
    import(&w.manifests, &w.from, "You research topics.");
    let build: BuildCustom = Arc::new(|_: &ImportedAgent| Err("its folder can't be made".into()));
    let driver = Arc::new(CustomAgents::new(
        Arc::clone(&w.manifests),
        build,
        Arc::new(|_: &AgentId| 0),
    ));
    let event = last_event(driver, "r1", "custom-scout").await;
    let EventBody::RunFailed(failed) = event.body else {
        panic!("expected run.failed");
    };
    assert_eq!(failed.reason, FailureReason::Adapter);
    assert!(
        failed.message.contains("its folder can't be made"),
        "{}",
        failed.message
    );
}

// ---- TP-CUS-08: its budget ----------------------------------------------------------------

#[test]
fn tp_cus_08_an_imported_agent_s_caps_apply_and_a_bad_monthly_cap_fails_closed() {
    let ledger = Arc::new(SpendLedger::default());
    let sup = Supervisor::with_ledger(
        SupervisorConfig::default(),
        BudgetConfig {
            per_run_cap_micro_usd: 250_000,
        },
        Arc::clone(&ledger),
        Arc::new(Says(String::new())),
        Arc::new(MemLog::default()),
        Arc::new(ManualClock::at(1_000)),
    );
    let within = imported(manifest(
        "anthropic",
        "claude-haiku-5-5",
        "[budget]\nper_run_usd = 0.05\nmonthly_usd = 20.0\n",
    ));
    let scout = AgentId::from("custom-scout");
    assert!(apply_limits(&sup, &ledger, std::slice::from_ref(&within)).is_empty());
    assert_eq!(sup.run_cap(&scout), 50_000);
    assert_eq!(ledger.agent_cap(&scout), 20_000_000);

    // $500 a month is above the $100 for all agents together: it can't spend until fixed.
    let above = imported(manifest(
        "anthropic",
        "claude-haiku-5-5",
        "[budget]\nmonthly_usd = 500.0\n",
    ));
    let problems = apply_limits(&sup, &ledger, std::slice::from_ref(&above));
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("Scout"), "{}", problems[0]);
    assert_eq!(ledger.agent_cap(&scout), 0);
    assert_eq!(
        sup.run_cap(&scout),
        250_000,
        "no per-run cap: the supervisor's"
    );
}

#[test]
fn tp_cus_05_a_meta_agent_runs_on_meta_s_responses_endpoint_with_its_persona() {
    let Ok(CustomClient::Responses(config)) =
        custom_client(&manifest("meta", "muse-spark-1.2", ""))
    else {
        panic!("expected the Responses client");
    };
    assert_eq!(config.provider, Provider::Meta);
    assert_eq!(config.url(), "https://api.meta.ai/v1/responses");
    assert_eq!(config.model, "muse-spark-1.2");
    assert_eq!(config.instructions.as_deref(), Some("You research topics."));
    let price = corral_adapters::catalog::model_choice(Provider::Meta, "muse-spark-1.2")
        .expect("in the catalog")
        .price;
    assert_eq!(config.price, price);
}

#[test]
fn tp_cus_05_an_openai_agent_runs_on_the_openai_key_through_corral_s_loop() {
    let Ok(CustomClient::Responses(config)) = custom_client(&manifest("openai", "gpt-6-luna", ""))
    else {
        panic!("expected the Responses client");
    };
    assert_eq!(config.provider, Provider::OpenAi);
    assert_eq!(config.url(), "https://api.openai.com/v1/responses");
    assert_eq!(config.model, "gpt-6-luna");
    assert_eq!(config.instructions.as_deref(), Some("You research topics."));
    let price = corral_adapters::catalog::model_choice(Provider::OpenAi, "gpt-6-luna")
        .expect("in the catalog")
        .price;
    assert_eq!(config.price, price);
}
