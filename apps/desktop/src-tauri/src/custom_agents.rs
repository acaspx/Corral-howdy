//! Imported agents in the corral (M5 item 5; TP-CUS-05..08). The manifest is the source: an
//! imported agent runs exactly as its manifest says, and nothing in the main window changes it.
//!
//! - **Its client** ([`custom_client`]): its provider's (the Responses API for xAI, Meta and
//!   OpenAI on its key, the Messages API for Anthropic), with its model at that model's list price, its persona as the
//!   instructions, and web search only when the manifest lists it.
//! - **Its drop** ([`custom_cards`]): shown, and taking tasks, while its provider's key is
//!   connected.
//! - **Its runs** ([`CustomAgents`]): the router's fallback. Each run reads the agent's manifest
//!   as it is now and uses the driver built from it, built again once the manifest or its MCP
//!   servers change. An agent that isn't imported, or can't be built, fails its run and says why.
//! - **Its budget** ([`apply_limits`]): its per-run cap (only ever below the corral's) and its
//!   monthly cap. A monthly cap that can't be used leaves it at $0 a month.

use crate::agent_manifests::{AgentManifests, ImportedAgent};
use crate::agent_names::AgentNames;
use corral_adapters::agent::ProviderTool;
use corral_adapters::catalog::model_choice;
use corral_adapters::catalog::{CliAgent, agent_for};
use corral_adapters::manifest::Manifest;
use corral_adapters::messages::MessagesConfig;
use corral_adapters::responses::ResponsesConfig;
use corral_core::budget::SpendLedger;
use corral_core::corral_view::AgentCard;
use corral_core::event::{EventBody, FailureReason, RunFailed};
use corral_core::ids::AgentId;
use corral_core::supervisor::{
    CancelToken, EventSink, RunDriver, RunFuture, RunRequest, Supervisor,
};
use corral_secrets::Provider;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The client an imported agent runs on.
#[derive(Debug, Clone)]
pub enum CustomClient {
    /// The Responses API: xAI's, Meta's or OpenAI's on its key.
    Responses(ResponsesConfig),
    /// Anthropic's Messages API.
    Messages(MessagesConfig),
}

/// The client `manifest` says: its provider's, with its model at its list price and its persona.
/// A model Corral has no price for never runs: its budget couldn't hold (TP-MAN-03).
pub fn custom_client(manifest: &Manifest) -> Result<CustomClient, String> {
    let provider = manifest.provider;
    let model = model_choice(provider, &manifest.model).ok_or_else(|| {
        format!(
            "Corral has no price for {}'s model {:?}, so it can't keep a budget for it.",
            provider.display_name(),
            manifest.model
        )
    })?;
    let persona = Some(manifest.persona.clone()).filter(|persona| !persona.is_empty());
    match provider {
        Provider::Xai => Ok(CustomClient::Responses(ResponsesConfig {
            price: model.price,
            instructions: persona,
            ..ResponsesConfig::xai(model.id)
        })),
        Provider::Anthropic => Ok(CustomClient::Messages(MessagesConfig {
            price: model.price,
            system: persona,
            web_search: manifest
                .provider_tools
                .iter()
                .any(|tool| tool == ProviderTool::WebSearch.name()),
            ..MessagesConfig::anthropic(model.id)
        })),
        Provider::Meta => Ok(CustomClient::Responses(ResponsesConfig {
            price: model.price,
            instructions: persona,
            ..ResponsesConfig::meta(model.id)
        })),
        // On the OpenAI key; an imported agent never runs on the ChatGPT plan.
        Provider::OpenAi => Ok(CustomClient::Responses(ResponsesConfig {
            price: model.price,
            instructions: persona,
            ..ResponsesConfig::openai(model.id)
        })),
    }
}

/// The drops for `agents` whose provider is `connected`, in the order given.
pub fn custom_cards(agents: &[ImportedAgent], connected: &[Provider]) -> Vec<AgentCard> {
    agents
        .iter()
        .filter(|agent| connected.contains(&agent.manifest.provider))
        .map(|agent| AgentCard {
            id: AgentId::from(agent.agent.as_str()),
            name: agent.manifest.name.as_str().to_owned(),
            monogram: agent.manifest.name.monogram(),
        })
        .collect()
}

/// The names a manifest can't take: what the corral's own agents go by now (renamed or not), and
/// the CLI agents the user `added` (TP-MAN-09). Imported agents aren't here: importing one of
/// their names replaces that agent, after its diff.
pub fn taken_names(names: &AgentNames, added: &[CliAgent]) -> Vec<String> {
    Provider::ALL
        .into_iter()
        .map(|provider| names.name_of(&agent_for(provider).id))
        .chain(added.iter().map(|cli| cli.agent_card().name))
        .collect()
}

/// Gives each of `agents` its manifest's caps: the per-run cap on `supervisor`, the monthly one
/// in `ledger`. A monthly cap above the cap for all agents leaves that agent at $0 a month (fail
/// closed); the problems say why, one per agent.
pub fn apply_limits(
    supervisor: &Supervisor,
    ledger: &SpendLedger,
    agents: &[ImportedAgent],
) -> Vec<String> {
    let mut problems = Vec::new();
    for agent in agents {
        let id = AgentId::from(agent.agent.as_str());
        supervisor.set_run_cap(&id, agent.manifest.per_run_micro_usd);
        if let Err(e) = ledger.set_agent_cap(&id, agent.manifest.monthly_micro_usd) {
            // $0 is at most the all-agents cap, so this always takes.
            if let Err(e) = ledger.set_agent_cap(&id, Some(0)) {
                eprintln!(
                    "corral: couldn't stop {}'s spending: {e}",
                    agent.manifest.name
                );
            }
            problems.push(format!(
                "{} can't spend until its manifest's monthly cap is fixed: {e}",
                agent.manifest.name
            ));
        }
    }
    problems
}

/// Builds an imported agent's driver from its manifest, or says why it can't run.
pub type BuildCustom =
    Arc<dyn Fn(&ImportedAgent) -> Result<Arc<dyn RunDriver>, String> + Send + Sync>;

/// A number that moves on whenever an agent's MCP servers change.
pub type CustomVersion = Arc<dyn Fn(&AgentId) -> u64 + Send + Sync>;

/// What an agent's driver was built from.
struct Built {
    manifest: Manifest,
    version: u64,
    driver: Arc<dyn RunDriver>,
}

/// Runs the imported agents, each on the driver built from its manifest as it is now.
pub struct CustomAgents {
    manifests: Arc<AgentManifests>,
    build: BuildCustom,
    version: CustomVersion,
    built: Mutex<HashMap<AgentId, Built>>,
}

impl CustomAgents {
    /// The agents in `manifests`, built by `build`, again whenever a manifest or `version`
    /// changes.
    pub fn new(manifests: Arc<AgentManifests>, build: BuildCustom, version: CustomVersion) -> Self {
        Self {
            manifests,
            build,
            version,
            built: Mutex::new(HashMap::new()),
        }
    }

    /// `agent`'s driver for its manifest as it is now, or why it can't run.
    fn driver(&self, agent: &AgentId) -> Result<Arc<dyn RunDriver>, String> {
        let imported = self
            .manifests
            .get(agent.as_str())?
            .ok_or_else(|| "This agent isn't in the corral any more.".to_owned())?;
        let version = (self.version)(agent);
        let name = imported.manifest.name.clone();
        let build = |imported: &ImportedAgent| {
            (self.build)(imported).map_err(|why| format!("{name} can't run: {why}"))
        };
        let Ok(mut built) = self.built.lock() else {
            // A poisoned cache only costs a build per run.
            return build(&imported);
        };
        if let Some(was) = built.get(agent)
            && was.version == version
            && was.manifest == imported.manifest
        {
            return Ok(Arc::clone(&was.driver));
        }
        let driver = build(&imported)?;
        built.insert(
            agent.clone(),
            Built {
                manifest: imported.manifest,
                version,
                driver: Arc::clone(&driver),
            },
        );
        Ok(driver)
    }
}

impl RunDriver for CustomAgents {
    fn pauses(&self, agent: &AgentId) -> bool {
        self.driver(agent).is_ok_and(|driver| driver.pauses(agent))
    }

    fn run(&self, request: RunRequest, sink: EventSink, cancel: CancelToken) -> RunFuture {
        match self.driver(&request.agent_id) {
            Ok(driver) => driver.run(request, sink, cancel),
            Err(why) => Box::pin(async move {
                // Refused only if the run already ended; the supervisor closes it out either way.
                let _ = sink.emit(EventBody::RunFailed(RunFailed {
                    reason: FailureReason::Adapter,
                    message: why,
                }));
            }),
        }
    }
}
