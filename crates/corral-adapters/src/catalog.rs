//! Which agent each provider's key brings into the corral, and the driver that routes each run to
//! its agent's provider (TP-VIEW-06).
//!
//! One agent per connected provider for now: Grok for xAI, Claude for Anthropic, GPT for OpenAI
//! and Muse Spark for the Meta Model API. Custom agents (several per provider, personas, tools)
//! arrive with manifests in M5. A provider whose client hasn't landed yet still gets its drop, and
//! a task given to it ends with a plain message; nothing is sent anywhere.

use crate::agent::ProviderTool;
use crate::linked::{LinkedApp, LinkedSettings};
use corral_core::budget::Price;
use corral_core::corral_view::AgentCard;
use corral_core::event::{EventBody, FailureReason, RunFailed};
use corral_core::ids::AgentId;
use corral_core::supervisor::{CancelToken, EventSink, RunDriver, RunFuture, RunRequest};
use corral_secrets::Provider;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The agent a provider's key brings.
pub fn agent_for(provider: Provider) -> AgentCard {
    let (id, name, monogram) = match provider {
        Provider::Xai => ("grok", "Grok", "G"),
        Provider::Anthropic => ("claude", "Claude", "C"),
        Provider::OpenAi => ("gpt", "GPT", "GP"),
        Provider::Meta => ("muse-spark", "Muse Spark", "MS"),
    };
    AgentCard {
        id: AgentId::from(id),
        name: name.into(),
        monogram: monogram.into(),
    }
}

/// The provider-side tools `provider`'s agent can be given (M3 item 4, TP-PROV-10): Claude's web
/// search so far. Grok's waits for a recording of xAI's search stream.
pub fn provider_tools(provider: Provider) -> &'static [ProviderTool] {
    match provider {
        Provider::Anthropic => &[ProviderTool::WebSearch],
        Provider::Xai | Provider::OpenAi | Provider::Meta => &[],
    }
}

/// The provider behind one of the catalog's agents.
pub fn provider_of(agent: &AgentId) -> Option<Provider> {
    Provider::ALL
        .into_iter()
        .find(|p| &agent_for(*p).id == agent)
}

/// The model Grok's agent uses. Model IDs are config (docs/01 §4); this is the skeleton's.
pub const GROK_MODEL: &str = "grok-4.7";

/// The model Claude's agent uses (SK-7).
pub const CLAUDE_MODEL: &str = "claude-sonnet-5-5";

/// The model GPT's agent uses on an OpenAI API key (M5 item 3). On a ChatGPT plan, its models
/// are the plan's.
pub const GPT_MODEL: &str = "gpt-6.2-sol";

/// The model Muse Spark's agent uses on the Meta Model API (M5 item 2).
pub const MUSE_MODEL: &str = "muse-spark-1.3";

/// A model an agent can be given, at its list price (TP-AED-02). The budget meters it at this
/// price, so a model is offered only with one checked on the provider's pricing page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelChoice {
    /// The model ID the provider's API takes.
    pub id: &'static str,
    /// Its name, for the agent editor.
    pub name: &'static str,
    /// Its list price.
    pub price: Price,
}

/// xAI's models (docs.x.ai pricing, checked 2026-11-24): every token of a request doubles in
/// price once its prompt reaches 200,000 tokens.
const XAI_MODELS: [ModelChoice; 1] = [ModelChoice {
    id: GROK_MODEL,
    name: "Grok 4.7",
    price: Price::per_million_tokens(2_000_000, 6_000_000)
        .with_long_prompt(200_000, 4_000_000, 12_000_000),
}];

/// Anthropic's models (platform.claude.com pricing, checked 2026-11-24), at the global rate.
/// Haiku 5.5 costs five times as much for a request whose prompt is over 100,000 tokens.
const ANTHROPIC_MODELS: [ModelChoice; 3] = [
    ModelChoice {
        id: CLAUDE_MODEL,
        name: "Claude Sonnet 5.5",
        price: Price::per_million_tokens(2_000_000, 10_000_000),
    },
    ModelChoice {
        id: "claude-opus-5-5",
        name: "Claude Opus 5.5",
        price: Price::per_million_tokens(4_000_000, 20_000_000),
    },
    ModelChoice {
        id: "claude-haiku-5-5",
        name: "Claude Haiku 5.5",
        price: Price::per_million_tokens(100_000, 500_000)
            .with_long_prompt(100_001, 500_000, 2_500_000),
    },
];

/// OpenAI's models on an API key (developers.openai.com pricing, checked 2026-12-01), at the
/// standard tier: a request whose prompt is over 272,000 tokens pays double for every input
/// token and one and a half times for every output token. Cached input costs less; metering it at
/// the full rate never under-counts.
const OPENAI_MODELS: [ModelChoice; 4] = [
    ModelChoice {
        id: GPT_MODEL,
        name: "GPT-6.2 Sol",
        price: Price::per_million_tokens(2_000_000, 10_000_000)
            .with_long_prompt(272_001, 4_000_000, 15_000_000),
    },
    ModelChoice {
        id: "gpt-6.2-astra",
        name: "GPT-6.2 Astra",
        price: Price::per_million_tokens(8_000_000, 40_000_000)
            .with_long_prompt(272_001, 16_000_000, 60_000_000),
    },
    ModelChoice {
        id: "gpt-6.1-terra",
        name: "GPT-6.1 Terra",
        price: Price::per_million_tokens(1_000_000, 5_000_000)
            .with_long_prompt(272_001, 2_000_000, 7_500_000),
    },
    ModelChoice {
        id: "gpt-6-luna",
        name: "GPT-6 Luna",
        price: Price::per_million_tokens(100_000, 500_000)
            .with_long_prompt(272_001, 200_000, 750_000),
    },
];

/// Muse Spark on the Meta Model API (dev.meta.ai pricing, checked 2026-12-01): every version at
/// $1.25 per million input tokens and $4.25 per million output tokens on the standard tier,
/// which keeps what's sent private. The contributor tier, cheaper because Meta trains on what's
/// sent, isn't offered. Cached input costs less; metering it at the full rate never under-counts.
const META_MODELS: [ModelChoice; 3] = [
    ModelChoice {
        id: MUSE_MODEL,
        name: "Muse Spark 1.3",
        price: Price::per_million_tokens(1_250_000, 4_250_000),
    },
    ModelChoice {
        id: "muse-spark-1.2",
        name: "Muse Spark 1.2",
        price: Price::per_million_tokens(1_250_000, 4_250_000),
    },
    ModelChoice {
        id: "muse-spark-1.1",
        name: "Muse Spark 1.1",
        price: Price::per_million_tokens(1_250_000, 4_250_000),
    },
];

/// True for a provider whose agent can run on the user's ChatGPT plan (ADR-017): while the plan
/// is signed in, its models come from the plan and it spends no dollars; without it, it runs on
/// the provider's API key at [`models`]' prices (M5 item 3).
pub fn runs_on_chatgpt_plan(provider: Provider) -> bool {
    match provider {
        Provider::OpenAi => true,
        Provider::Xai | Provider::Anthropic | Provider::Meta => false,
    }
}

/// The models `provider`'s agent can be given, its default first; none for a provider without
/// a client yet.
pub fn models(provider: Provider) -> &'static [ModelChoice] {
    match provider {
        Provider::Xai => &XAI_MODELS,
        Provider::Anthropic => &ANTHROPIC_MODELS,
        Provider::Meta => &META_MODELS,
        Provider::OpenAi => &OPENAI_MODELS,
    }
}

/// `provider`'s model `id`, if Corral offers it.
pub fn model_choice(provider: Provider, id: &str) -> Option<&'static ModelChoice> {
    models(provider).iter().find(|m| m.id == id)
}

/// The model `provider`'s agent uses, for the providers with a client so far. The nightly live
/// check makes sure each is still listed (EV-PROV-03).
pub fn default_model(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::Xai => Some(GROK_MODEL),
        Provider::Anthropic => Some(CLAUDE_MODEL),
        Provider::Meta => Some(MUSE_MODEL),
        Provider::OpenAi => Some(GPT_MODEL),
    }
}

/// The agents for the connected providers, in the order Settings lists providers (until usage
/// ranking lands, M4).
pub fn agents_for(connected: &[Provider]) -> Vec<AgentCard> {
    Provider::ALL
        .into_iter()
        .filter(|p| connected.contains(p))
        .map(agent_for)
        .collect()
}

/// Everything in the corral: the agents for the connected providers, then the linked apps the
/// user chose to show (ADR-005).
pub fn corral_agents(connected: &[Provider], linked: &LinkedSettings) -> Vec<AgentCard> {
    let mut cards = agents_for(connected);
    cards.extend(linked.shown().into_iter().map(LinkedApp::agent_card));
    cards
}

/// A CLI agent Corral launches over the Agent Client Protocol once the user adds it (M5,
/// ADR-017). Each is its own agent, beside its provider's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CliAgent {
    /// Anthropic's Claude Code, on the user's Anthropic key (TP-ACP-16).
    ClaudeCode,
}

impl CliAgent {
    /// Every CLI agent, in the order the corral adds them.
    pub const ALL: [Self; 1] = [Self::ClaudeCode];

    /// Its drop.
    pub fn agent_card(self) -> AgentCard {
        let (id, name, monogram) = match self {
            Self::ClaudeCode => ("claude-code", "Claude Code", "CC"),
        };
        AgentCard {
            id: AgentId::from(id),
            name: name.into(),
            monogram: monogram.into(),
        }
    }

    /// The provider whose key it runs on.
    pub fn provider(self) -> Provider {
        match self {
            Self::ClaudeCode => Provider::Anthropic,
        }
    }

    /// The CLI agent behind one of the corral's agents.
    pub fn from_agent(agent: &AgentId) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|cli| &cli.agent_card().id == agent)
    }
}

/// The `added` CLI agents whose key is `connected`, in [`CliAgent::ALL`] order.
pub fn cli_agents_for(connected: &[Provider], added: &[CliAgent]) -> Vec<AgentCard> {
    CliAgent::ALL
        .into_iter()
        .filter(|cli| added.contains(cli) && connected.contains(&cli.provider()))
        .map(CliAgent::agent_card)
        .collect()
}

/// Runs each task with its agent's driver, else the fallback (the custom agents', TP-CUS-03). An
/// agent with neither ends its run with a message.
pub struct AgentRouter {
    drivers: HashMap<AgentId, Arc<dyn RunDriver>>,
    fallback: Option<Arc<dyn RunDriver>>,
}

impl AgentRouter {
    /// A router over these drivers, by agent.
    pub fn new(drivers: HashMap<AgentId, Arc<dyn RunDriver>>) -> Self {
        Self {
            drivers,
            fallback: None,
        }
    }

    /// The same, running agents with no driver of their own on `fallback`.
    pub fn with_fallback(self, fallback: Arc<dyn RunDriver>) -> Self {
        Self {
            fallback: Some(fallback),
            ..self
        }
    }

    fn driver(&self, agent: &AgentId) -> Option<&Arc<dyn RunDriver>> {
        self.drivers.get(agent).or(self.fallback.as_ref())
    }
}

impl RunDriver for AgentRouter {
    /// Whether the agent's own driver pauses; an agent with no driver yet can't.
    fn pauses(&self, agent: &AgentId) -> bool {
        self.driver(agent)
            .is_some_and(|driver| driver.pauses(agent))
    }

    fn run(&self, request: RunRequest, sink: EventSink, cancel: CancelToken) -> RunFuture {
        if let Some(driver) = self.driver(&request.agent_id) {
            return driver.run(request, sink, cancel);
        }
        let name = provider_of(&request.agent_id)
            .map(|p| agent_for(p).name)
            .unwrap_or_else(|| request.agent_id.to_string());
        Box::pin(async move {
            // Refused only if the run already ended; the supervisor closes it out either way.
            let _ = sink.emit(EventBody::RunFailed(RunFailed {
                reason: FailureReason::Adapter,
                message: format!(
                    "{name} can't take tasks yet: its client arrives in an upcoming update."
                ),
            }));
        })
    }
}

/// The version of an agent's settings, read when a run starts: it changes when they're saved.
pub type SettingsVersion = Arc<dyn Fn() -> u64 + Send + Sync>;

/// Builds the agent for its settings as they are now.
pub type BuildAgent = Arc<dyn Fn() -> Arc<dyn RunDriver> + Send + Sync>;

/// An agent rebuilt for the settings it has when each run starts (TP-PED-07): a saved policy
/// applies from the agent's next run, without a restart. It builds again only when the
/// settings' version changed; a run already going keeps the driver it started on.
pub struct Rebuilt {
    version: SettingsVersion,
    build: BuildAgent,
    built: Mutex<Option<(u64, Arc<dyn RunDriver>)>>,
}

impl Rebuilt {
    /// An agent built by `build`, again whenever `version` changes.
    pub fn new(version: SettingsVersion, build: BuildAgent) -> Self {
        Self {
            version,
            build,
            built: Mutex::new(None),
        }
    }

    /// The driver for the settings as they are now.
    fn current(&self) -> Arc<dyn RunDriver> {
        let version = (self.version)();
        let Ok(mut built) = self.built.lock() else {
            // A poisoned cache only costs a build per run.
            return (self.build)();
        };
        match built.as_ref() {
            Some((at, driver)) if *at == version => Arc::clone(driver),
            Some(_) | None => {
                let driver = (self.build)();
                *built = Some((version, Arc::clone(&driver)));
                driver
            }
        }
    }
}

impl RunDriver for Rebuilt {
    /// Whether the agent as it's built now pauses.
    fn pauses(&self, agent: &AgentId) -> bool {
        self.current().pauses(agent)
    }

    fn run(&self, request: RunRequest, sink: EventSink, cancel: CancelToken) -> RunFuture {
        self.current().run(request, sink, cancel)
    }
}

/// Whether a switch is on, read when a run starts.
pub type SwitchState = Arc<dyn Fn() -> bool + Send + Sync>;

/// One agent built two ways, with a provider-side tool and without (TP-PROV-13). Each run goes to
/// one or the other by the switch as it is when the run starts, so turning a tool on or off
/// changes only later runs, and needs no restart.
pub struct Switched {
    on: Arc<dyn RunDriver>,
    off: Arc<dyn RunDriver>,
    state: SwitchState,
}

impl Switched {
    /// Runs go to `on` while `state` says so, otherwise to `off`.
    pub fn new(on: Arc<dyn RunDriver>, off: Arc<dyn RunDriver>, state: SwitchState) -> Self {
        Self { on, off, state }
    }
}

impl RunDriver for Switched {
    /// Either build may take the next run, so both must pause.
    fn pauses(&self, agent: &AgentId) -> bool {
        self.on.pauses(agent) && self.off.pauses(agent)
    }

    fn run(&self, request: RunRequest, sink: EventSink, cancel: CancelToken) -> RunFuture {
        if (self.state)() {
            self.on.run(request, sink, cancel)
        } else {
            self.off.run(request, sink, cancel)
        }
    }
}
