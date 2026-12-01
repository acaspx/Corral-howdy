//! The sign-in (MCP authorization, "Authorization Flow Steps"; TP-MCP-86..91). Corral is a
//! public client: no secret, PKCE `S256` always.
//!
//! 1. [`choose_client`]: Corral's Client ID Metadata Document address where the server takes one,
//!    else a dynamic registration as a native app (RFC 7591), made for this sign-in.
//! 2. [`authorization_request`]: the address to open in the browser, with PKCE, a fresh `state`,
//!    the `resource` (RFC 8707) and the scopes; and the [`Pending`] record to check the answer.
//! 3. [`Pending::code`]: the answer's `state` must match, and its `iss` must be the issuer (RFC
//!    9207: required when the server says it sends one, compared whenever present). A refusal is
//!    shown by its standard code only.
//! 4. [`exchange`] and [`refresh`]: the token endpoint, with the `resource` again. A refresh
//!    replaces the access token, and the refresh token when the server rotates it.

use super::{AuthServer, Discovered, Fetch, MAX_FIELD, OAuthError};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Corral's client ID: the address of its Client ID Metadata Document (ADR-019).
pub const CLIENT_ID_METADATA: &str = "https://studioacas.com/corral/oauth/client.json";

/// The longest token kept, in bytes.
const MAX_TOKEN: usize = 16 * 1024;
/// How much earlier than the server says a token is treated as expired, in seconds.
const EARLY: u64 = 60;

/// The OAuth error codes Corral shows (RFC 6749, RFC 8707); any other is "an error".
const KNOWN_ERRORS: [&str; 11] = [
    "access_denied",
    "invalid_request",
    "unauthorized_client",
    "unsupported_response_type",
    "invalid_scope",
    "server_error",
    "temporarily_unavailable",
    "invalid_grant",
    "invalid_client",
    "unsupported_grant_type",
    "invalid_target",
];

/// A PKCE pair: a random verifier and its `S256` challenge (RFC 7636).
pub struct Pkce {
    verifier: String,
}

impl std::fmt::Debug for Pkce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pkce(…)")
    }
}

impl Pkce {
    /// A fresh pair, from 32 random bytes.
    pub fn new() -> Result<Self, OAuthError> {
        Ok(Self {
            verifier: random(32)?,
        })
    }

    /// The verifier: 43 characters of base64url.
    pub fn verifier(&self) -> &str {
        &self.verifier
    }

    /// `BASE64URL(SHA256(verifier))`.
    pub fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()))
    }
}

/// `bytes` random bytes, base64url.
fn random(bytes: usize) -> Result<String, OAuthError> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf)
        .map_err(|e| OAuthError::Unreachable(format!("no random numbers: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Corral's client ID at `server`: its metadata document's address where `server` takes one,
/// else a registration made now for `redirect_uri`.
pub async fn choose_client(
    fetch: &dyn Fetch,
    server: &AuthServer,
    redirect_uri: &str,
) -> Result<String, OAuthError> {
    if server.client_id_metadata_document_supported {
        return Ok(CLIENT_ID_METADATA.to_owned());
    }
    let Some(endpoint) = &server.registration_endpoint else {
        return Err(OAuthError::NoClient(server.issuer.clone()));
    };
    let body = json!({
        "client_name": "Corral",
        "client_uri": "https://studioacas.com/corral",
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": "native",
    });
    let reply = fetch
        .post(endpoint, "application/json", body.to_string().into_bytes())
        .await
        .map_err(OAuthError::Unreachable)?;
    let doc = object(&reply.body);
    if !(200..300).contains(&reply.status) {
        return Err(OAuthError::RegistrationRefused(code_of(doc.as_ref())));
    }
    doc.as_ref()
        .and_then(|d| d.get("client_id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= MAX_FIELD)
        .map(str::to_owned)
        .ok_or_else(|| OAuthError::RegistrationRefused("no client ID in its answer".into()))
}

/// A sign-in under way: what's needed to check the answer and exchange its code. Never shown.
pub struct Pending {
    state: String,
    verifier: String,
    issuer: String,
    iss_required: bool,
    client_id: String,
    redirect_uri: String,
    resource: String,
    scopes: Vec<String>,
    token_endpoint: String,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending")
            .field("issuer", &self.issuer)
            .finish_non_exhaustive()
    }
}

/// The address to open in the browser to sign in to `found`'s server as `client_id`, returning
/// to `redirect_uri`, and the record to check the answer with.
pub fn authorization_request(
    found: &Discovered,
    client_id: &str,
    redirect_uri: &str,
) -> Result<(String, Pending), OAuthError> {
    let pkce = Pkce::new()?;
    let state = random(24)?;
    let mut url = url::Url::parse(&found.server.authorization_endpoint)
        .map_err(|_| OAuthError::BadMetadata("its authorization endpoint isn't a URL".into()))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("code_challenge", &pkce.challenge())
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("resource", &found.resource);
        if !found.scopes.is_empty() {
            q.append_pair("scope", &found.scopes.join(" "));
        }
    }
    let pending = Pending {
        state,
        verifier: pkce.verifier,
        issuer: found.server.issuer.clone(),
        iss_required: found.server.iss_parameter_supported,
        client_id: client_id.to_owned(),
        redirect_uri: redirect_uri.to_owned(),
        resource: found.resource.clone(),
        scopes: found.scopes.clone(),
        token_endpoint: found.server.token_endpoint.clone(),
    };
    Ok((url.into(), pending))
}

impl Pending {
    /// Whether the answer's `query` carries this sign-in's `state`: one that doesn't is from a
    /// stale tab or another page, and the wait goes on.
    pub fn is_for(&self, query: &str) -> bool {
        let states: Vec<String> = url::form_urlencoded::parse(query.as_bytes())
            .filter(|(k, _)| k == "state")
            .map(|(_, v)| v.into_owned())
            .collect();
        matches!(states.as_slice(), [state] if same(state, &self.state))
    }

    /// The code in the answer's `query` (the redirect's query string), once its `state` and
    /// `iss` check out; else why not.
    pub fn code(&self, query: &str) -> Result<String, OAuthError> {
        let mut state = None;
        let mut iss = None;
        let mut code = None;
        let mut error = None;
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            let slot = match key.as_ref() {
                "state" => &mut state,
                "iss" => &mut iss,
                "code" => &mut code,
                "error" => &mut error,
                _ => continue,
            };
            if slot.is_some() {
                // A parameter twice: nothing in this answer is trusted.
                return Err(OAuthError::Untrusted);
            }
            *slot = Some(value.into_owned());
        }
        if !same(state.as_deref().unwrap_or_default(), &self.state) || state.is_none() {
            return Err(OAuthError::Untrusted);
        }
        match iss.as_deref() {
            Some(iss) if iss != self.issuer => return Err(OAuthError::Untrusted),
            None if self.iss_required => return Err(OAuthError::Untrusted),
            Some(_) | None => {}
        }
        if let Some(error) = error {
            return Err(OAuthError::Denied(known(&error)));
        }
        code.filter(|c| !c.is_empty() && c.len() <= MAX_FIELD)
            .ok_or(OAuthError::Untrusted)
    }
}

/// Whether `a` and `b` are equal, comparing every byte.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// A signed-in server: where its tokens come from and the tokens. Kept in the Keychain as JSON;
/// `Debug` never shows a token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    /// The authorization server that issued the tokens.
    pub issuer: String,
    /// Where they're refreshed.
    pub token_endpoint: String,
    /// Corral's client ID there.
    pub client_id: String,
    /// The MCP server they're for (RFC 8707).
    pub resource: String,
    /// The scopes asked for.
    pub scopes: Vec<String>,
    access_token: String,
    refresh_token: Option<String>,
    /// When the access token expires, in seconds since 1970, if the server said.
    pub expires_at: Option<u64>,
}

impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignIn")
            .field("issuer", &self.issuer)
            .field("resource", &self.resource)
            .field("expires_at", &self.expires_at)
            .field("refreshable", &self.refresh_token.is_some())
            .finish_non_exhaustive()
    }
}

impl SignIn {
    /// The access token, for the `Authorization` header and nowhere else.
    pub fn access_token(&self) -> &str {
        &self.access_token
    }

    /// Whether the access token has expired at `now` (a minute early, to be safe).
    pub fn expired(&self, now: u64) -> bool {
        self.expires_at
            .is_some_and(|at| now.saturating_add(EARLY) >= at)
    }

    /// Whether it can be refreshed without signing in again.
    pub fn refreshable(&self) -> bool {
        self.refresh_token.is_some()
    }

    /// The sign-in as JSON, for the Keychain.
    pub fn to_json(&self) -> Result<String, OAuthError> {
        serde_json::to_string(self).map_err(|e| OAuthError::BadToken(e.to_string()))
    }

    /// A sign-in read back from the Keychain.
    pub fn from_json(text: &str) -> Result<Self, OAuthError> {
        serde_json::from_str(text)
            .map_err(|_| OAuthError::BadToken("the kept sign-in can't be read".into()))
    }
}

/// Exchanges the answer's `code` for tokens, at `now` (seconds since 1970).
pub async fn exchange(
    fetch: &dyn Fetch,
    pending: &Pending,
    code: &str,
    now: u64,
) -> Result<SignIn, OAuthError> {
    let body = form(&[
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", &pending.redirect_uri),
        ("client_id", &pending.client_id),
        ("code_verifier", &pending.verifier),
        ("resource", &pending.resource),
    ]);
    let tokens = token_request(fetch, &pending.token_endpoint, body).await?;
    Ok(SignIn {
        issuer: pending.issuer.clone(),
        token_endpoint: pending.token_endpoint.clone(),
        client_id: pending.client_id.clone(),
        resource: pending.resource.clone(),
        scopes: pending.scopes.clone(),
        expires_at: tokens.expires_in.map(|s| now.saturating_add(s)),
        access_token: tokens.access,
        refresh_token: tokens.refresh,
    })
}

/// New tokens for `signed`, at `now`. Without a refresh token, the user signs in again.
pub async fn refresh(fetch: &dyn Fetch, signed: &SignIn, now: u64) -> Result<SignIn, OAuthError> {
    let Some(refresh_token) = &signed.refresh_token else {
        return Err(OAuthError::SignInAgain);
    };
    let body = form(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", &signed.client_id),
        ("resource", &signed.resource),
    ]);
    let tokens = token_request(fetch, &signed.token_endpoint, body).await?;
    Ok(SignIn {
        expires_at: tokens.expires_in.map(|s| now.saturating_add(s)),
        access_token: tokens.access,
        // A server that rotates sends a new one; one that doesn't keeps the old one valid.
        refresh_token: tokens.refresh.or_else(|| signed.refresh_token.clone()),
        ..signed.clone()
    })
}

struct Tokens {
    access: String,
    refresh: Option<String>,
    expires_in: Option<u64>,
}

async fn token_request(
    fetch: &dyn Fetch,
    endpoint: &str,
    body: String,
) -> Result<Tokens, OAuthError> {
    let reply = fetch
        .post(
            endpoint,
            "application/x-www-form-urlencoded",
            body.into_bytes(),
        )
        .await
        .map_err(OAuthError::Unreachable)?;
    let doc = object(&reply.body);
    if reply.status != 200 {
        return Err(OAuthError::TokenRefused(code_of(doc.as_ref())));
    }
    let doc = doc.ok_or_else(|| OAuthError::BadToken("its answer isn't JSON".into()))?;
    let token = |field: &str| {
        doc.get(field)
            .and_then(Value::as_str)
            .filter(|t| {
                !t.is_empty() && t.len() <= MAX_TOKEN && t.bytes().all(|b| b.is_ascii_graphic())
            })
            .map(str::to_owned)
    };
    let access = token("access_token")
        .ok_or_else(|| OAuthError::BadToken("its answer has no usable access token".into()))?;
    let bearer = doc
        .get("token_type")
        .and_then(Value::as_str)
        .is_some_and(|t| t.eq_ignore_ascii_case("bearer"));
    if !bearer {
        return Err(OAuthError::BadToken(
            "its token isn't a bearer token".into(),
        ));
    }
    Ok(Tokens {
        access,
        refresh: token("refresh_token"),
        expires_in: doc.get("expires_in").and_then(Value::as_u64),
    })
}

fn form(fields: &[(&str, &str)]) -> String {
    let mut out = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in fields {
        out.append_pair(k, v);
    }
    out.finish()
}

/// `body` as a JSON object, if it is one and isn't too big.
fn object(body: &[u8]) -> Option<Value> {
    if body.len() > super::MAX_METADATA {
        return None;
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
}

/// The standard error code in an error answer, or "an error".
fn code_of(doc: Option<&Value>) -> String {
    known(
        doc.and_then(|d| d.get("error"))
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )
}

fn known(code: &str) -> String {
    if KNOWN_ERRORS.contains(&code) {
        code.to_owned()
    } else {
        "an error".to_owned()
    }
}
