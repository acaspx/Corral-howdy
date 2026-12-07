//! The Agent Client Protocol, Corral's side (M5, Spike S4, ADR-017). Corral is the ACP *client*:
//! it opens a session with a CLI agent (Claude Code, Grok Build, Codex CLI, Gemini CLI, Devin)
//! over the agent's stdio, sends it prompts and turns what it streams back into [`AcpUpdate`]s.
//!
//! The agent runs its own loop and tools, so it's only as gated as what Corral serves it. With an
//! [`AcpHost`] that serves them ([`Gated`]), the agent's file reads and writes go through the
//! run's `ToolRunner`, and each permission request is a gated call answered with a one-time
//! option (TP-ACP-08, 09). Without one ([`Refusing`]), Corral advertises nothing, refuses file
//! requests, and cancels every permission request (TP-ACP-11..14). With [`Terminals`] too, the
//! agent's terminal is served, each command starting only through the gate (TP-ACP-15).

mod claude_code;
mod driver;
mod host;
mod pin;
mod process;
mod rpc;
mod session;
mod terminal;

pub use claude_code::ClaudeCode;
pub use driver::{AcpDriver, START_ROOM_MICRO_USD};
pub use host::{
    AcpHost, Gated, PermissionAsk, Permit, Refusing, TerminalCall, permission_tool,
    permission_tools,
};
pub use pin::sha256_file;
pub use process::{AgentCommand, AgentProcess, PASSED_ON, STDERR_KEPT, scrubbed_env};
// The guards live with the MCP servers they also protect (corral_tools::child).
pub use corral_tools::child::{GRACE, Limits, REAP_FLAG, Reaper, reap_if_asked, run as reap};
pub use rpc::{MAX_LINE, RpcError};
pub use session::{AcpSession, AcpUpdate, StopReason, TurnUsage};
pub use terminal::{OUTPUT_KEPT, Start, Terminals, command_line};

/// What can go wrong talking to an ACP agent. Messages never carry secrets: an agent's own error
/// message is untrusted text and is shown as such.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AcpError {
    /// The agent closed its end, or exited.
    #[error("the agent closed the connection")]
    Closed,
    /// The agent sent something that isn't the protocol.
    #[error("the agent broke the protocol: {0}")]
    Protocol(String),
    /// The agent answered a request with an error.
    #[error("the agent answered with an error ({code}): {message}")]
    Agent {
        /// The JSON-RPC error code.
        code: i64,
        /// The agent's message. Untrusted text.
        message: String,
    },
    /// Writing to the agent failed.
    #[error("couldn't write to the agent: {0}")]
    Io(String),
    /// A lock was poisoned by a panic elsewhere.
    #[error("the session's state is poisoned")]
    Poisoned,
}
