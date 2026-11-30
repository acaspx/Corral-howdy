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
//! - **The mode that asks.** The session is kept in `default`, where Claude Code asks before it
//!   edits or runs anything; `bypassPermissions` and the other modes are switched back, or the
//!   run stops (TP-ACP-06).
//! - **Pinned:** the adapter runs only while its entry file matches the SHA-256 it was added with
//!   (T23). The pin covers that file, not the packages it loads.

use super::driver::AcpDriver;
use super::process::AgentCommand;
use corral_secrets::{Provider, SecretStore};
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
    /// What to check when it can't sign in.
    pub const SIGN_IN_HINT: &str = "Check the Anthropic key in Settings: Claude Code in Corral runs on your key, never your Claude plan.";

    /// The command: the adapter, with no arguments, and its config folder mapped in.
    pub fn command(&self) -> AgentCommand {
        AgentCommand {
            program: self.program.clone(),
            args: Vec::new(),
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
    }
}
