//! Each agent's settings, saved (M4 item 6; TP-AED-03..04, TP-ANM-02): the model it uses, its
//! own monthly cap and its name. What can be chosen is the core's: the models are the catalog's, each at its
//! checked price (`corral_adapters::catalog::models`), and a cap is held by the spend ledger,
//! which refuses one above the all-agents cap. This only keeps the choices.
//!
//! - **One file per agent**: `<app data>/agents/<agent>.toml`, written through a temporary file
//!   and a rename.
//! - **No file means the defaults**: the agent's default model and the default cap.
//! - **Fails closed.** A file that's there but can't be used (unreadable, over
//!   [`MAX_SETTINGS_FILE_BYTES`], not the format, an unknown key, a model Corral doesn't offer that
//!   agent) is an error naming the file, never the defaults. At launch that agent's monthly cap
//!   is then $0 ([`seed_caps`]), so a broken file never quietly raises a cap the user lowered.
//! - **GPT keeps a model for each way it runs.** On the ChatGPT plan (TP-SUB-08): the plan's
//!   slug in `model`, kept as text and only checked to be a plain one
//!   ([`AgentSettings::plan_model`]), since the plan's list is fetched at run time. On an OpenAI
//!   API key (M5 item 3, TP-GPTKEY-03): one of the priced models in `key_model`, which
//!   [`AgentSettings::load`] gives. Saving either keeps the other.
//! - **Plain names only.** An agent ID that isn't letters, digits, `-` and `_` is refused, so a
//!   path never leaves the folder.

use corral_adapters::catalog::{
    ModelChoice, agent_for, model_choice, models, provider_of, runs_on_chatgpt_plan,
};
use corral_adapters::chatgpt::is_plan_slug;
use corral_adapters::messages::MessagesConfig;
use corral_adapters::responses::ResponsesConfig;
use corral_core::agent_name::AgentName;
use corral_core::budget::SpendLedger;
use corral_core::ids::AgentId;
use corral_secrets::Provider;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The largest settings file read, in bytes.
pub const MAX_SETTINGS_FILE_BYTES: usize = 4 * 1024;

/// The longest agent ID used as a file name.
const MAX_ID_CHARS: usize = 64;

/// One agent's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSetup {
    /// The model it uses on its API key; none for an agent whose provider has no client yet.
    pub model: Option<&'static ModelChoice>,
    /// Its own monthly cap, or `None` for the default.
    pub monthly_cap_micro_usd: Option<u64>,
}

/// The file, as it's written.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SetupFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    /// For an agent that can run on a ChatGPT plan: its model on the provider's API key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    monthly_cap_micro_usd: Option<u64>,
}

/// The agents' saved settings, in one folder.
#[derive(Debug, Clone)]
pub struct AgentSettings {
    dir: PathBuf,
}

impl AgentSettings {
    /// The settings kept in `dir` (made when the first one is saved).
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// `agent`'s settings: its saved file, or the defaults when it has none. An error says which
    /// file can't be used and why.
    pub fn load(&self, agent: &AgentId) -> Result<AgentSetup, String> {
        let (path, file) = self.read(agent)?;
        let Some(file) = file else {
            return Ok(defaults(agent));
        };
        let fail = |why: String| format!("{}: {why}", path.display());
        let model = if on_plan(agent) {
            // `model` is the plan's, kept as text (`plan_model`); the key's is `key_model`.
            if let Some(id) = &file.model {
                plan_slug(agent, id).map_err(fail)?;
            }
            match file.key_model {
                None => defaults(agent).model,
                Some(id) => Some(offered(agent, &id).map_err(fail)?),
            }
        } else {
            if file.key_model.is_some() {
                return Err(fail(format!(
                    "{agent} doesn't run on a ChatGPT plan, so it has no key_model"
                )));
            }
            match file.model {
                None => defaults(agent).model,
                Some(id) => Some(offered(agent, &id).map_err(fail)?),
            }
        };
        Ok(AgentSetup {
            model,
            monthly_cap_micro_usd: file.monthly_cap_micro_usd,
        })
    }

    /// The model `agent` asked for on the ChatGPT plan (TP-SUB-08), if one was saved; `None` is
    /// the plan's first. Only an agent that runs on the plan has one: anything else is an error
    /// naming the file, as is a model that isn't a plain slug.
    pub fn plan_model(&self, agent: &AgentId) -> Result<Option<String>, String> {
        let (path, file) = self.read(agent)?;
        let fail = |why: String| format!("{}: {why}", path.display());
        if !on_plan(agent) {
            return Err(fail(format!("{agent} doesn't run on a ChatGPT plan")));
        }
        let Some(model) = file.and_then(|f| f.model) else {
            return Ok(None);
        };
        plan_slug(agent, &model).map_err(fail)?;
        Ok(Some(model))
    }

    /// `agent`'s saved name (TP-ANM-02), if it was renamed. An error says which file can't be
    /// used and why, including a name that is another agent's catalog name.
    pub fn name(&self, agent: &AgentId) -> Result<Option<AgentName>, String> {
        let (path, file) = self.read(agent)?;
        let Some(text) = file.and_then(|f| f.name) else {
            return Ok(None);
        };
        let fail = |why: String| format!("{}: {why}", path.display());
        let name = AgentName::new(&text).map_err(|e| fail(e.to_string()))?;
        not_anothers(agent, &name).map_err(fail)?;
        Ok(Some(name))
    }

    /// Saves `agent`'s model and cap, keeping its saved name: a temporary file, then a rename.
    /// A file that can't be read is replaced.
    pub fn save(&self, agent: &AgentId, setup: &AgentSetup) -> Result<(), String> {
        let kept = self.kept(agent);
        let name = kept.name;
        let file = if on_plan(agent) {
            // An agent on the plan keeps its plan model, which `setup` can't hold, and its key
            // model unless `setup` names one.
            SetupFile {
                name,
                model: kept.model.filter(|m| is_plan_slug(m)),
                key_model: setup
                    .model
                    .map(|m| m.id.to_owned())
                    .or(kept.key_model.filter(|id| offered(agent, id).is_ok())),
                monthly_cap_micro_usd: setup.monthly_cap_micro_usd,
            }
        } else {
            SetupFile {
                name,
                model: setup.model.map(|m| m.id.to_owned()),
                key_model: None,
                monthly_cap_micro_usd: setup.monthly_cap_micro_usd,
            }
        };
        self.write(agent, &file)
    }

    /// Saves `agent`'s name, or `None` to go back to its catalog name, keeping its model and
    /// cap. Another agent's catalog name is refused, and so is a file that can't be read: it may
    /// hold a cap the user lowered.
    pub fn save_name(&self, agent: &AgentId, name: Option<&AgentName>) -> Result<(), String> {
        if let Some(name) = name {
            not_anothers(agent, name)?;
        }
        let (_, file) = self.read(agent)?;
        let file = SetupFile {
            name: name.map(|n| n.as_str().to_owned()),
            ..file.unwrap_or_default()
        };
        self.write(agent, &file)
    }

    /// Saves `agent`'s name, model and cap in one write, replacing a file that can't be read
    /// (the agent editor's save). Another agent's catalog name is refused.
    pub fn save_all(
        &self,
        agent: &AgentId,
        setup: &AgentSetup,
        name: Option<&AgentName>,
    ) -> Result<(), String> {
        if let Some(name) = name {
            not_anothers(agent, name)?;
        }
        let key_model = setup.model.map(|m| m.id.to_owned());
        let file = if on_plan(agent) {
            // The key's model; the plan's is kept.
            SetupFile {
                name: name.map(|n| n.as_str().to_owned()),
                model: self.kept(agent).model.filter(|m| is_plan_slug(m)),
                key_model,
                monthly_cap_micro_usd: setup.monthly_cap_micro_usd,
            }
        } else {
            SetupFile {
                name: name.map(|n| n.as_str().to_owned()),
                model: key_model,
                key_model: None,
                monthly_cap_micro_usd: setup.monthly_cap_micro_usd,
            }
        };
        self.write(agent, &file)
    }

    /// What `agent`'s file holds now, or nothing when it has none or can't be read (a save
    /// replaces it either way).
    fn kept(&self, agent: &AgentId) -> SetupFile {
        match self.read(agent) {
            Ok((_, Some(file))) => file,
            Ok((_, None)) | Err(_) => SetupFile::default(),
        }
    }

    /// [`Self::save_all`] for an agent on the ChatGPT plan (TP-SUB-08): its name, its cap and the
    /// plan model it asked for (`None` for the plan's first), in one write. A model that isn't a
    /// plain slug is refused, and so is an agent that doesn't run on the plan.
    pub fn save_all_on_plan(
        &self,
        agent: &AgentId,
        setup: &AgentSetup,
        plan_model: Option<&str>,
        name: Option<&AgentName>,
    ) -> Result<(), String> {
        if !on_plan(agent) {
            return Err(format!("{agent} doesn't run on a ChatGPT plan"));
        }
        if let Some(model) = plan_model {
            plan_slug(agent, model)?;
        }
        if let Some(name) = name {
            not_anothers(agent, name)?;
        }
        // The plan's model; the key's is kept.
        let key_model = self
            .kept(agent)
            .key_model
            .filter(|id| offered(agent, id).is_ok());
        self.write(
            agent,
            &SetupFile {
                name: name.map(|n| n.as_str().to_owned()),
                model: plan_model.map(str::to_owned),
                key_model,
                monthly_cap_micro_usd: setup.monthly_cap_micro_usd,
            },
        )
    }

    /// The file's path, and what it holds if it's there. An error says which file can't be used.
    fn read(&self, agent: &AgentId) -> Result<(PathBuf, Option<SetupFile>), String> {
        let path = self.path(agent)?;
        let fail = |why: String| format!("{}: {why}", path.display());
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((path, None)),
            Err(e) => return Err(fail(e.to_string())),
        };
        if bytes.len() > MAX_SETTINGS_FILE_BYTES {
            return Err(fail(format!(
                "the file is {} bytes; the most is 4 KB",
                bytes.len()
            )));
        }
        let text = String::from_utf8(bytes).map_err(|_| fail("it isn't text".into()))?;
        // The full text quotes the line it stopped at, folded onto one line.
        let file: SetupFile = toml::from_str(&text).map_err(|e| {
            fail(
                e.to_string()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })?;
        Ok((path, Some(file)))
    }

    /// Writes `file` for `agent`: a temporary file, then a rename.
    fn write(&self, agent: &AgentId, file: &SetupFile) -> Result<(), String> {
        let path = self.path(agent)?;
        let fail = |why: String| format!("Couldn't save {agent}'s settings: {why}");
        let text = toml::to_string(file).map_err(|e| fail(e.to_string()))?;
        std::fs::create_dir_all(&self.dir).map_err(|e| fail(e.to_string()))?;
        let mut temp = path.clone().into_os_string();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        std::fs::write(&temp, text.as_bytes()).map_err(|e| fail(e.to_string()))?;
        if let Err(e) = std::fs::rename(&temp, &path) {
            if let Err(cleanup) = std::fs::remove_file(&temp) {
                eprintln!("corral: couldn't remove {}: {cleanup}", temp.display());
            }
            return Err(fail(e.to_string()));
        }
        Ok(())
    }

    /// `<dir>/<agent>.toml`, for a plain agent ID only.
    fn path(&self, agent: &AgentId) -> Result<PathBuf, String> {
        let id = agent.as_str();
        let plain = !id.is_empty()
            && id.chars().count() <= MAX_ID_CHARS
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !plain {
            return Err(format!("{id:?} isn't an agent Corral keeps settings for"));
        }
        Ok(Path::new(&self.dir).join(format!("{id}.toml")))
    }
}

/// Refuses `name` for `agent` if it is another agent's catalog name, so every agent's default
/// folder stays its own.
fn not_anothers(agent: &AgentId, name: &AgentName) -> Result<(), String> {
    match Provider::ALL
        .into_iter()
        .map(agent_for)
        .find(|card| card.id != *agent && name.same_as(&card.name))
    {
        Some(card) => Err(format!("{:?} is {}'s name", name.as_str(), card.name)),
        None => Ok(()),
    }
}

/// The defaults: the agent's default model, and the default cap.
fn defaults(agent: &AgentId) -> AgentSetup {
    AgentSetup {
        model: provider_of(agent).and_then(|p| models(p).first()),
        monthly_cap_micro_usd: None,
    }
}

/// True for an agent that runs on the user's ChatGPT plan.
fn on_plan(agent: &AgentId) -> bool {
    provider_of(agent).is_some_and(runs_on_chatgpt_plan)
}

/// `id` as a model the plan could have listed, or why not.
fn plan_slug(agent: &AgentId, id: &str) -> Result<(), String> {
    if is_plan_slug(id) {
        Ok(())
    } else {
        Err(format!(
            "{id:?} isn't a model a ChatGPT plan lists for {agent}"
        ))
    }
}

/// `id` as one of the models Corral offers `agent`, or why not.
fn offered(agent: &AgentId, id: &str) -> Result<&'static ModelChoice, String> {
    let Some(provider) = provider_of(agent) else {
        return Err(format!("{id:?} isn't a model Corral offers for {agent}"));
    };
    let name = agent_for(provider).name;
    model_choice(provider, id)
        .ok_or_else(|| format!("{id:?} isn't a model Corral offers for {name}"))
}

/// Gives each of `agents` its saved monthly cap. A file that can't be used, or a cap above the
/// all-agents cap, leaves that agent at $0 (fail closed); the problems say why, one per agent.
pub fn seed_caps(
    ledger: &SpendLedger,
    settings: &AgentSettings,
    agents: &[AgentId],
) -> Vec<String> {
    let mut problems = Vec::new();
    for agent in agents {
        let name = provider_of(agent).map_or_else(|| agent.to_string(), |p| agent_for(p).name);
        let wanted = settings.load(agent).and_then(|setup| {
            ledger
                .set_agent_cap(agent, setup.monthly_cap_micro_usd)
                .map_err(|e| e.to_string())
        });
        if let Err(why) = wanted {
            // $0 is at most the all-agents cap, so this always takes.
            if let Err(e) = ledger.set_agent_cap(agent, Some(0)) {
                eprintln!("corral: couldn't stop {name}'s spending: {e}");
            }
            problems.push(format!(
                "{name} can't spend until its settings are fixed: {why}"
            ));
        }
    }
    problems
}

/// Grok's client, for `model` at its price.
pub fn responses_config(model: &ModelChoice) -> ResponsesConfig {
    ResponsesConfig {
        price: model.price,
        ..ResponsesConfig::xai(model.id)
    }
}

/// GPT's client on the OpenAI API key, for `model` at its price (M5 item 3).
pub fn openai_config(model: &ModelChoice) -> ResponsesConfig {
    ResponsesConfig {
        price: model.price,
        ..ResponsesConfig::openai(model.id)
    }
}

/// Muse Spark's client on the Meta Model API, for `model` at its price.
pub fn meta_config(model: &ModelChoice) -> ResponsesConfig {
    ResponsesConfig {
        price: model.price,
        ..ResponsesConfig::meta(model.id)
    }
}

/// Claude's client, for `model` at its price.
pub fn messages_config(model: &ModelChoice) -> MessagesConfig {
    MessagesConfig {
        price: model.price,
        ..MessagesConfig::anthropic(model.id)
    }
}
