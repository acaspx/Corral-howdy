//! Corral's own MCP client (M5 item 6; docs/01 §4; security model T23, T28, T29). Corral
//! connects MCP servers itself, never through a vendor's hosted connector, so every MCP call can
//! go through the policy and, when it asks, a checkpoint (Spike S3, R1).
//!
//! Everything a server sends is untrusted:
//! - a tool is offered only under a name the policy can use (`<server>/<tool>`,
//!   [`corral_policy::mcp_tool`]); others are left out and listed;
//! - descriptions, names and output are cleaned of control and bidi characters and capped
//!   ([`MAX_DESCRIPTION`], [`MAX_OUTPUT`]); a tool's hints (`readOnlyHint`) are kept only to show;
//! - lines are bounded ([`MAX_LINE`]); one that isn't JSON-RPC ends the session;
//! - Corral offers the server no capabilities, so it can't ask Corral for anything: its requests
//!   get "method not found", except `ping`.
//!
//! A server runs as a child process ([`McpProcess`]): by absolute path, only while its SHA-256 is
//! the one recorded, in its own process group, with a scrubbed environment plus the secrets named
//! for it.

mod client;
mod config;
mod http;
mod hub;
pub mod oauth;
mod offer;
mod process;
mod rpc;

pub use client::{McpClient, McpOutput, McpTool, ServerInfo, ToolList};
pub use config::{
    MAX_ARGS, MAX_SECRETS, MAX_SERVERS, McpConfigError, McpList, RemoteConfig, ServerConfig,
    ServerLaunch, checked_launch, list_from_toml, list_to_toml, servers_from_toml, servers_to_toml,
};
pub use http::{Http, HttpReply, ReqwestHttp};
pub use hub::{Connected, Connector, Hub, ProcessConnector, SecretLookup, ServerStatus, SignIns};
pub use offer::{McpCallTool, offer};
pub use process::{McpCommand, McpProcess, PASSED_ON, STDERR_KEPT, scrubbed_env, sha256_file};

use std::time::Duration;

/// The MCP version Corral asks for.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// The versions Corral speaks: tools work the same in each.
pub const SUPPORTED_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// The longest line Corral reads from a server, in bytes.
pub const MAX_LINE: usize = 4 * 1024 * 1024;
/// The most tools Corral takes from one server.
pub const MAX_TOOLS: usize = 256;
/// The most pages of tools Corral asks a server for.
pub const MAX_PAGES: usize = 16;
/// The longest tool description kept, in characters.
pub const MAX_DESCRIPTION: usize = 2_000;
/// The largest input schema kept, in bytes of JSON.
pub const MAX_SCHEMA: usize = 64 * 1024;
/// The most of a call's output kept, in characters. The gateway caps what the model sees
/// further (T30).
pub const MAX_OUTPUT: usize = 200_000;
/// How long Corral waits for an answer.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// Why talking to an MCP server failed. Messages from the server are cleaned and capped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum McpError {
    /// The server couldn't be started.
    #[error("couldn't start the MCP server: {0}")]
    Launch(String),
    /// Its program isn't the one the user added (TP-MAN-04).
    #[error("{0} changed since it was added, so Corral won't run it")]
    Changed(String),
    /// It sent something that isn't MCP over JSON-RPC, or a version Corral doesn't speak.
    #[error("the MCP server broke the protocol: {0}")]
    Protocol(String),
    /// It answered with an error.
    #[error("the MCP server said: {message} ({code})")]
    Server {
        /// The JSON-RPC error code.
        code: i64,
        /// Its message, cleaned.
        message: String,
    },
    /// It didn't answer in time.
    #[error("the MCP server didn't answer {0} in time")]
    Timeout(String),
    /// It closed the connection.
    #[error("the MCP server closed the connection")]
    Closed,
    /// Reading or writing its pipes failed.
    #[error("talking to the MCP server failed: {0}")]
    Io(String),
    /// The server refused Corral's token (HTTP 401 or 403). Its words aren't repeated.
    #[error("the MCP server refused the token Corral sent (HTTP {0})")]
    Unauthorized(u16),
    /// A server or tool name Corral can't use.
    #[error("{0:?} isn't an MCP name Corral can use")]
    BadName(String),
    /// A lock was poisoned by a panic elsewhere.
    #[error("the MCP connection's state was poisoned")]
    Poisoned,
}
