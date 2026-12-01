//! Signing in to remote MCP servers with OAuth 2.1 (M5 item 6; ADR-019). This module is the
//! client side of the MCP authorization spec, step by step:
//!
//! - [`Challenge`]: the `Bearer` challenge in a 401's `WWW-Authenticate` header.
//! - [`discover`]: the server's Protected Resource Metadata (RFC 9728) and its authorization
//!   server's metadata (RFC 8414, OpenID Connect Discovery), checked as the spec requires
//!   (TP-MCP-80..85).
//! - [`choose_client`], [`authorization_request`], [`Pending::code`], [`exchange`], [`refresh`]:
//!   the sign-in itself, PKCE `S256`, `state` and `iss` checked, tokens for the `resource`
//!   (TP-MCP-86..91).
//! - [`Callback`] and [`sign_in`]: the loopback callback and the whole sign-in, from the
//!   server's 401 to tokens (TP-MCP-92..94).
//!
//! Everything a server sends is untrusted: bounded ([`MAX_METADATA`]) and never quoted in an
//! error. Every address is HTTPS, or plain HTTP only when the MCP server itself is on this Mac.

mod callback;
mod challenge;
mod discovery;
mod flow;

pub use callback::{CALLBACK_PATH, Callback};
pub use challenge::Challenge;
pub use discovery::{AuthServer, Discovered, discover};
pub use flow::{
    CLIENT_ID_METADATA, Pending, Pkce, SignIn, authorization_request, choose_client, exchange,
    refresh,
};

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

/// Sends a GET or a POST: HTTPS in the app, a fake in tests. Redirects aren't followed.
pub trait Fetch: Send + Sync {
    /// GETs `url`, or says why it couldn't.
    fn get(&self, url: &str) -> BoxFuture<'static, Result<Fetched, String>>;

    /// POSTs `body` as `content_type` to `url`, or says why it couldn't. A fetcher that only
    /// reads can't.
    fn post(
        &self,
        url: &str,
        _content_type: &str,
        _body: Vec<u8>,
    ) -> BoxFuture<'static, Result<Fetched, String>> {
        let url = url.to_owned();
        Box::pin(async move { Err(format!("can't POST to {url}")) })
    }

    /// The `WWW-Authenticate` header of the MCP server at `url`'s answer to a request without a
    /// token, if it answered 401 with one. A fetcher that can't ask says none, and discovery uses
    /// the well-known addresses.
    fn challenge(&self, _url: &str) -> BoxFuture<'static, Result<Option<String>, String>> {
        Box::pin(async { Ok(None) })
    }
}

/// How long a sign-in waits for the user in the browser.
pub const SIGN_IN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Signs in to the MCP server at `server_url`: its 401's challenge, discovery, a loopback
/// callback, Corral's client ID, the browser opened with `open`, the answer within `timeout`,
/// and the code exchanged for tokens. Only ever started by the user (ADR-019).
pub async fn sign_in(
    fetch: &dyn Fetch,
    server_url: &str,
    open: &(dyn Fn(&str) -> Result<(), String> + Send + Sync),
    timeout: std::time::Duration,
) -> Result<SignIn, OAuthError> {
    let challenge = match fetch.challenge(server_url).await {
        Ok(Some(header)) => Challenge::parse(&header),
        // No challenge: the well-known addresses are tried.
        Ok(None) => None,
        Err(e) => {
            eprintln!(
                "corral: couldn't get the MCP server's sign-in challenge ({e}); trying its well-known addresses"
            );
            None
        }
    };
    let found = discover(fetch, server_url, challenge.as_ref()).await?;
    let callback = Callback::bind().await?;
    let redirect = callback.redirect_uri();
    let client_id = choose_client(fetch, &found.server, &redirect).await?;
    let (url, pending) = authorization_request(&found, &client_id, &redirect)?;
    open(&url).map_err(OAuthError::Browser)?;
    let code = callback.wait(&pending, timeout).await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| OAuthError::BadToken("this Mac's clock is before 1970".into()))?
        .as_secs();
    exchange(fetch, &pending, &code, now).await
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
    /// The authorization server takes neither Corral's metadata document nor a registration.
    #[error("{0} has no way for Corral to sign in: no client metadata documents, no registration")]
    NoClient(String),
    /// The authorization server refused to register Corral (its standard error code).
    #[error("the sign-in service wouldn't register Corral: {0}")]
    RegistrationRefused(String),
    /// The sign-in answer's `state` or `iss` didn't check out, so nothing in it is used.
    #[error("the sign-in answer couldn't be trusted, so Corral ignored it. Try signing in again.")]
    Untrusted,
    /// The user or the server said no (its standard error code).
    #[error("the sign-in was refused: {0}")]
    Denied(String),
    /// The token endpoint said no (its standard error code).
    #[error("the sign-in service refused the token request: {0}")]
    TokenRefused(String),
    /// The token endpoint's answer can't be used.
    #[error("the sign-in service's answer can't be used: {0}")]
    BadToken(String),
    /// A sign-in service couldn't be reached.
    #[error("couldn't reach the sign-in service: {0}")]
    Unreachable(String),
    /// The tokens can't be refreshed: the user signs in again.
    #[error("the sign-in has ended. Sign in again.")]
    SignInAgain,
    /// The browser couldn't be opened.
    #[error("couldn't open the browser to sign in: {0}")]
    Browser(String),
    /// The user didn't finish signing in in time.
    #[error("the sign-in wasn't finished in time. Try again.")]
    TimedOut,
}
