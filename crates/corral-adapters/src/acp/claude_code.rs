//! Claude Code as a Corral agent (ADR-017; TP-ACP-16). Corral runs Anthropic's Claude Code through
//! its Agent Client Protocol adapter (`@agentclientprotocol/claude-agent-acp`, built on the
//! Claude Agent SDK) on the user's own Anthropic API key. Anthropic doesn't let third-party apps
//! use a Claude plan, so Corral never offers a Claude sign-in and keeps Claude Code from finding
//! one:
//!
//! - **The key** comes from the Keychain when each run starts and goes only to the adapter's
//!   process as `ANTHROPIC_API_KEY`, never to the commands it runs through Corral's terminal.
//! - **Its own config folder.** `CLAUDE_CONFIG_DIR` points at a folder of Corral's, so it never
//!   reads the user's Claude sign-in, or the allow rules and default mode in their own Claude
//!   settings. A project's `.claude` settings can still pre-approve its own tools (T22): the
//!   deploy sheet says so.
//! - **The adapter's own guard.** It's launched with `--hide-claude-auth`, which hides the
//!   claude.ai login and refuses any session a Claude plan would pay for.
//! - **The mode that asks.** Claude Code's settings in that folder, which Corral writes before
//!   each run, make `default` its mode (it would start in `auto`, where Claude decides) and turn
//!   `auto` and `bypassPermissions` off, and each session opens with bypass refused. The session
//!   is kept in `default` all the same: another mode is switched back, or the run stops
//!   (TP-ACP-06).
//! - **What Corral decides.** The adapter runs Claude Code's own Read, Edit and Bash tools, so
//!   Corral decides each permission request (an edit, a command) and Claude Code then carries it
//!   out itself; what it reads, searches or lists doesn't ask (ADR-017: Partial).
//! - **Pinned:** the adapter runs only while its entry file matches the SHA-256 it was added with
//!   (T23). The pin covers that file, not the packages it loads.

use super::driver::AcpDriver;
use super::process::AgentCommand;
use corral_secrets::{Provider, SecretStore};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

/// How Corral launches Claude Code for one agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeCode {
    /// The adapter's entry file (`claude-agent-acp`), by absolute path.
    pub program: PathBuf,
    /// Its SHA-256 when the user added it, lowercase hex.
    pub sha256: String,
    /// The folder it works in.
    pub cwd: PathBuf,
    /// A folder of Corral's for Claude Code's own config, sessions and settings.
    pub config_dir: PathBuf,
}

impl ClaudeCode {
    /// The npm package Corral launches.
    pub const PACKAGE: &str = "@agentclientprotocol/claude-agent-acp";
    /// The permission mode Corral keeps it in: it asks before edits and commands.
    pub const MODE: &str = "default";
    /// Where it reads the Anthropic key.
    pub const KEY_VAR: &str = "ANTHROPIC_API_KEY";
    /// The adapter's guard against billing a Claude plan.
    pub const HIDE_CLAUDE_AUTH: &str = "--hide-claude-auth";
    /// Claude Code's settings in its config folder: ask by default, and no auto or bypass mode.
    pub const SETTINGS: &str = r#"{
  "permissions": {
    "defaultMode": "default",
    "disableAutoMode": "disable",
    "disableBypassPermissionsMode": "disable"
  }
}
"#;
    /// What to check when it can't sign in.
    pub const SIGN_IN_HINT: &str = "Check the Anthropic key in Settings: Claude Code in Corral runs on your key, never your Claude plan.";

    /// The command: the adapter with its guard, and its config folder mapped in.
    pub fn command(&self) -> AgentCommand {
        AgentCommand {
            program: self.program.clone(),
            args: vec![Self::HIDE_CLAUDE_AUTH.to_owned()],
            cwd: self.cwd.clone(),
            mapped: vec![(
                "CLAUDE_CONFIG_DIR".to_owned(),
                self.config_dir.to_string_lossy().into_owned(),
            )],
        }
    }

    /// A driver that runs it pinned, on the Anthropic key in `keys`, in the mode that asks. Add
    /// the gate with [`AcpDriver::with_tools`] and [`AcpDriver::with_terminals`].
    pub fn driver(&self, keys: Arc<dyn SecretStore>) -> AcpDriver {
        AcpDriver::new(self.command())
            .with_pin(self.sha256.clone())
            .with_key(Self::KEY_VAR, Provider::Anthropic, keys)
            .with_mode(Self::MODE)
            .with_sign_in_hint(Self::SIGN_IN_HINT)
            .with_reported_cost()
            .with_session_meta(
                json!({"claudeCode": {"options": {"allowDangerouslySkipPermissions": false}}}),
            )
            .with_config_file(self.config_dir.join("settings.json"), Self::SETTINGS)
    }
}
