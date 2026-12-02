//! Onboarding: the first agent in under 3 minutes (M8 item 4; decided 2026-12-02, TP-ONB-*).
//!
//! Until it's done, the main window shows a welcome flow instead of the settings page: pick an
//! agent, connect it, give it a first task. This keeps whether it's done (`onboarding.json` in
//! Corral's folder), lists the corral's agents for the last step, and sends that one first task
//! through the corral's own controls, the same way a drop's card does, once. Someone who has run
//! a task already is done. Connecting uses the key, ChatGPT, Claude Code and import commands the
//! settings page uses; this adds only a fixed link to each provider's key page.

use crate::chatgpt_signin::open_url;
use corral_secrets::Provider;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tauri::State;

/// The largest `onboarding.json` read.
pub const MAX_ONBOARDING_BYTES: usize = 1_024;

/// An agent in the corral that can take the first task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct FirstAgent {
    /// Its ID, e.g. `grok`.
    pub agent: String,
    /// Its name now.
    pub name: String,
}

/// What the window needs to know: whether to show the welcome flow, and who could take the first
/// task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingStatus {
    /// Onboarding is over: skipped, a first task sent, or a task run before.
    pub done: bool,
    /// The corral's agents that take tasks, in the corral's order.
    pub agents: Vec<FirstAgent>,
}

/// The corral, as onboarding sees it.
pub trait FirstRun: Send + Sync {
    /// The agents that take tasks.
    fn agents(&self) -> Vec<FirstAgent>;
    /// Whether any run was ever logged.
    fn has_runs(&self) -> Result<bool, String>;
    /// Gives `agent` a task, as a drop's card does.
    fn deploy(&self, agent: &str, prompt: &str) -> Result<(), String>;
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    done: bool,
}

/// Onboarding's state; the corral attaches once it opens.
pub struct Onboarding {
    path: PathBuf,
    corral: OnceLock<Arc<dyn FirstRun>>,
}

impl Onboarding {
    /// Onboarding kept at `path`.
    pub fn open(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            corral: OnceLock::new(),
        }
    }

    /// Lets onboarding see the corral. The first one attached stays.
    pub fn attach(&self, corral: Arc<dyn FirstRun>) {
        if self.corral.set(corral).is_err() {
            eprintln!("corral: onboarding already sees a corral");
        }
    }

    fn saved_done(&self) -> Result<bool, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(format!("Couldn't read onboarding's file: {e}")),
        };
        if bytes.len() > MAX_ONBOARDING_BYTES {
            return Err("Onboarding's file is too large to be Corral's.".into());
        }
        serde_json::from_slice::<Saved>(&bytes)
            .map(|saved| saved.done)
            .map_err(|e| format!("Onboarding's file is damaged: {e}"))
    }

    fn save_done(&self) -> Result<(), String> {
        let io = |e: std::io::Error| format!("Couldn't save that onboarding is done: {e}");
        let bytes = serde_json::to_vec(&Saved { done: true })
            .map_err(|e| format!("Couldn't save that onboarding is done: {e}"))?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let mut temp = self.path.clone().into_os_string();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        std::fs::write(&temp, &bytes).map_err(io)?;
        std::fs::rename(&temp, &self.path).map_err(io)
    }

    /// Whether onboarding is done, and the corral's agents.
    pub fn status(&self) -> Result<OnboardingStatus, String> {
        let saved = self.saved_done()?;
        let Some(corral) = self.corral.get() else {
            return Ok(OnboardingStatus {
                done: saved,
                agents: Vec::new(),
            });
        };
        let done = saved || corral.has_runs()?;
        Ok(OnboardingStatus {
            done,
            agents: corral.agents(),
        })
    }

    /// Skips the rest: onboarding is done for good.
    pub fn finish(&self) -> Result<OnboardingStatus, String> {
        self.save_done()?;
        self.status()
    }

    /// Sends the first task to an agent in the corral, then onboarding is done. Only while it
    /// isn't: after that, tasks go from the corral. A refused task leaves it open.
    pub fn first_task(&self, agent: &str, prompt: &str) -> Result<OnboardingStatus, String> {
        let status = self.status()?;
        if status.done {
            return Err("Corral is set up. Give tasks from the corral.".into());
        }
        let Some(corral) = self.corral.get() else {
            return Err("The corral isn't open yet, so the task wasn't sent.".into());
        };
        if !status.agents.iter().any(|a| a.agent == agent) {
            return Err(format!(
                "{agent} isn't in the corral, so the task wasn't sent."
            ));
        }
        corral.deploy(agent, prompt)?;
        self.save_done()?;
        self.status()
    }
}

/// The page where a provider's API keys are made: a fixed HTTPS URL on its own site (TP-ONB-06).
pub fn key_page(provider: Provider) -> &'static str {
    match provider {
        Provider::Xai => "https://console.x.ai/",
        Provider::Anthropic => "https://platform.claude.com/settings/keys",
        Provider::OpenAi => "https://platform.openai.com/api-keys",
        Provider::Meta => "https://dev.meta.ai/",
    }
}

/// Command: whether onboarding is done, and the corral's agents.
#[tauri::command(async)]
pub fn onboarding_status(
    onboarding: State<'_, Arc<Onboarding>>,
) -> Result<OnboardingStatus, String> {
    onboarding.status()
}

/// Command: skip the rest of onboarding.
#[tauri::command(async)]
pub fn finish_onboarding(
    onboarding: State<'_, Arc<Onboarding>>,
) -> Result<OnboardingStatus, String> {
    onboarding.finish()
}

/// Command: the first task, once (TP-ONB-04).
#[tauri::command(async)]
pub fn first_task(
    onboarding: State<'_, Arc<Onboarding>>,
    agent: String,
    prompt: String,
) -> Result<OnboardingStatus, String> {
    onboarding.first_task(&agent, &prompt)
}

/// Command: open a provider's key page in the browser.
#[tauri::command(async)]
pub fn open_key_page(provider: Provider) -> Result<(), String> {
    open_url(key_page(provider))
}
