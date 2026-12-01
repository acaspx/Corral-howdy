//! Signing in to remote MCP servers with OAuth 2.1 (M5 item 6; ADR-019). This module is the
//! client side of the MCP authorization spec, step by step:
//!
//! - [`Challenge`]: the `Bearer` challenge in a 401's `WWW-Authenticate` header.
//! - [`discover`]: the server's Protected Resource Metadata (RFC 9728) and its authorization
//!   server's metadata (RFC 8414, OpenID Connect Discovery), checked as the spec requires
//!   (TP-MCP-80..85).
//!
//! Everything a server sends is untrusted: bounded ([`MAX_METADATA`]) and never quoted in an
//! error. Every address is HTTPS, or plain HTTP only when the MCP server itself is on this Mac.

mod challenge;
mod discovery;

pub use challenge::Challenge;
pub use discovery::{AuthServer, Discovered, discover};

use crate::BoxFuture;

/// The largest metadata document read, in bytes.
pub const MAX_METADATA: usize = 64 * 1024;
/// The most authorization servers tried for one MCP server.
pub const MAX_AUTH_SERVERS: usize = 4;
/// The most scopes kept.
pub const MAX_SCOPES: usize = 64;
/// The longest address or scope kept, in bytes.
pub const MAX_FIELD: usize = 2048;

/// What a GET got back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The HTTP status.
    pub status: u16,
    /// The body, at most [`MAX_METADATA`] bytes and one more (so a longer one is seen as such).
    pub body: Vec<u8>,
}

/// Sends a GET: HTTPS in the app, a fake in tests. Redirects aren't followed.
pub trait Fetch: Send + Sync {
    /// GETs `url`, or says why it couldn't.
    fn get(&self, url: &str) -> BoxFuture<'static, Result<Fetched, String>>;
}

/// Why signing in to an MCP server couldn't go on. Never holds what a server sent, nor a token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OAuthError {
    /// No metadata where the spec says to look.
    #[error("the server doesn't say where to sign in: no metadata at {0}")]
    NoMetadata(String),
    /// Metadata that can't be used, and why (in Corral's words).
    #[error("the server's sign-in metadata can't be used: {0}")]
    BadMetadata(String),
    /// An address that isn't HTTPS (plain HTTP is only for a server on this Mac).
    #[error("{0} isn't HTTPS, so Corral won't use it to sign in")]
    NotHttps(String),
    /// The authorization server offers no PKCE `S256`, which the spec requires.
    #[error("{0} doesn't offer PKCE (S256), so Corral won't sign in there")]
    NoPkce(String),
}
