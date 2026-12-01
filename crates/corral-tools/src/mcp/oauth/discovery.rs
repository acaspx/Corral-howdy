//! Where to sign in (MCP authorization, "Authorization Server Discovery"; TP-MCP-81..85).
//!
//! 1. The Protected Resource Metadata: at the challenge's `resource_metadata` address when there
//!    is one, else at `/.well-known/oauth-protected-resource` with the server's path inserted,
//!    then at the root. Its `resource` must cover the server's address.
//! 2. Each listed authorization server in turn (at most [`MAX_AUTH_SERVERS`]): its metadata at
//!    the RFC 8414 and OpenID Connect addresses in the spec's order, used only when its `issuer`
//!    is exactly the one listed, with HTTPS endpoints and PKCE `S256`.
//! 3. The scopes: the challenge's, else the resource metadata's `scopes_supported`.

use super::{Challenge, Fetch, MAX_AUTH_SERVERS, MAX_FIELD, MAX_METADATA, MAX_SCOPES, OAuthError};
use serde_json::Value;
use url::Url;

/// An authorization server, as its checked metadata describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthServer {
    /// Its issuer, exactly as the resource metadata listed it and its metadata repeated it.
    pub issuer: String,
    /// Where the browser goes to sign in.
    pub authorization_endpoint: String,
    /// Where codes and refresh tokens are exchanged.
    pub token_endpoint: String,
    /// Where a client can register dynamically (RFC 7591), if it can.
    pub registration_endpoint: Option<String>,
    /// Whether it takes a Client ID Metadata Document's address as a client ID.
    pub client_id_metadata_document_supported: bool,
    /// Whether it puts `iss` in its answers (RFC 9207), so one without it is refused.
    pub iss_parameter_supported: bool,
    /// The scopes it lists.
    pub scopes_supported: Vec<String>,
}

/// Where and how to sign in to one MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovered {
    /// The resource the tokens are for (RFC 8707), as the server's metadata names it.
    pub resource: String,
    /// The authorization server to sign in at.
    pub server: AuthServer,
    /// The scopes to ask for: the challenge's, else the server's `scopes_supported`.
    pub scopes: Vec<String>,
}

/// Where and how to sign in to the MCP server at `server_url`, given its 401's `challenge`.
pub async fn discover(
    fetch: &dyn Fetch,
    server_url: &str,
    challenge: Option<&Challenge>,
) -> Result<Discovered, OAuthError> {
    let server = Url::parse(server_url)
        .map_err(|_| OAuthError::BadMetadata("the server's address isn't a URL".into()))?;
    let local = is_loopback(&server);
    let resource_doc = match challenge.and_then(|c| c.resource_metadata.as_deref()) {
        Some(address) => {
            let url = allowed(address, local)?;
            fetch_json(fetch, url.as_str())
                .await?
                .ok_or_else(|| OAuthError::NoMetadata(short(url.as_str())))?
        }
        None => {
            let mut found = None;
            let tried = resource_addresses(&server);
            for url in &tried {
                if let Some(doc) = fetch_json(fetch, url.as_str()).await? {
                    found = Some(doc);
                    break;
                }
            }
            found.ok_or_else(|| {
                OAuthError::NoMetadata(
                    tried
                        .iter()
                        .map(Url::as_str)
                        .collect::<Vec<_>>()
                        .join(" or "),
                )
            })?
        }
    };

    let resource = text(&resource_doc, "resource")
        .ok_or_else(|| OAuthError::BadMetadata("it names no resource".into()))?;
    if !covers(&resource, &server) {
        return Err(OAuthError::BadMetadata(
            "the resource it names isn't this server's address".into(),
        ));
    }
    let issuers: Vec<String> = strings(&resource_doc, "authorization_servers");
    if issuers.is_empty() {
        return Err(OAuthError::BadMetadata(
            "it names no authorization server".into(),
        ));
    }
    let mut last = None;
    let mut chosen = None;
    for issuer in issuers.iter().take(MAX_AUTH_SERVERS) {
        match auth_server(fetch, issuer, local).await {
            Ok(found) => {
                chosen = Some(found);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let server = match (chosen, last) {
        (Some(found), _) => found,
        (None, Some(e)) => return Err(e),
        (None, None) => {
            return Err(OAuthError::BadMetadata(
                "it names no authorization server".into(),
            ));
        }
    };
    let scopes = match challenge.and_then(|c| c.scope.as_deref()) {
        Some(scope) => scope
            .split_whitespace()
            .filter(|s| s.len() <= MAX_FIELD)
            .take(MAX_SCOPES)
            .map(str::to_owned)
            .collect(),
        None => strings(&resource_doc, "scopes_supported"),
    };
    Ok(Discovered {
        resource,
        server,
        scopes,
    })
}

/// The authorization server `issuer`, from its checked metadata.
async fn auth_server(
    fetch: &dyn Fetch,
    issuer: &str,
    local: bool,
) -> Result<AuthServer, OAuthError> {
    let url = allowed(issuer, local)?;
    let tried = auth_addresses(&url);
    let mut doc = None;
    for address in &tried {
        if let Some(found) = fetch_json(fetch, address.as_str()).await? {
            doc = Some(found);
            break;
        }
    }
    let doc = doc.ok_or_else(|| {
        OAuthError::NoMetadata(
            tried
                .iter()
                .map(Url::as_str)
                .collect::<Vec<_>>()
                .join(" or "),
        )
    })?;
    // RFC 8414 §3.3: the issuer must be the one the address was made from, exactly.
    if text(&doc, "issuer").as_deref() != Some(issuer) {
        return Err(OAuthError::BadMetadata(format!(
            "the metadata for {} names another issuer",
            short(issuer)
        )));
    }
    let endpoint = |field: &str| -> Result<String, OAuthError> {
        let value = text(&doc, field).ok_or_else(|| {
            OAuthError::BadMetadata(format!("{} gives no {field}", short(issuer)))
        })?;
        allowed(&value, local)?;
        Ok(value)
    };
    let authorization_endpoint = endpoint("authorization_endpoint")?;
    let token_endpoint = endpoint("token_endpoint")?;
    let registration_endpoint = match doc.get("registration_endpoint") {
        None | Some(Value::Null) => None,
        Some(_) => Some(endpoint("registration_endpoint")?),
    };
    if !strings(&doc, "code_challenge_methods_supported")
        .iter()
        .any(|m| m == "S256")
    {
        return Err(OAuthError::NoPkce(short(issuer)));
    }
    let flag = |field: &str| doc.get(field).and_then(Value::as_bool).unwrap_or(false);
    Ok(AuthServer {
        issuer: issuer.to_owned(),
        authorization_endpoint,
        token_endpoint,
        registration_endpoint,
        client_id_metadata_document_supported: flag("client_id_metadata_document_supported"),
        iss_parameter_supported: flag("authorization_response_iss_parameter_supported"),
        scopes_supported: strings(&doc, "scopes_supported"),
    })
}

/// The Protected Resource Metadata addresses for `server`, in the spec's order.
fn resource_addresses(server: &Url) -> Vec<Url> {
    let path = server.path().trim_end_matches('/');
    let mut addresses = Vec::new();
    if !path.is_empty() {
        addresses.push(at(
            server,
            &format!("/.well-known/oauth-protected-resource{path}"),
        ));
    }
    addresses.push(at(server, "/.well-known/oauth-protected-resource"));
    addresses
}

/// The authorization server metadata addresses for `issuer`, in the spec's order.
fn auth_addresses(issuer: &Url) -> Vec<Url> {
    let path = issuer.path().trim_end_matches('/');
    let mut addresses = Vec::new();
    for suffix in ["oauth-authorization-server", "openid-configuration"] {
        addresses.push(at(issuer, &format!("/.well-known/{suffix}{path}")));
    }
    if !path.is_empty() {
        addresses.push(at(
            issuer,
            &format!("{path}/.well-known/openid-configuration"),
        ));
    }
    addresses
}

/// `url`'s origin with `path`, no query or fragment.
fn at(url: &Url, path: &str) -> Url {
    let mut out = url.clone();
    out.set_path(path);
    out.set_query(None);
    out.set_fragment(None);
    out
}

/// `address` as a URL Corral may fetch or send the user to: HTTPS, or plain HTTP to this Mac
/// when the MCP server is on this Mac; no user, password or fragment.
fn allowed(address: &str, local: bool) -> Result<Url, OAuthError> {
    let shown = || short(address);
    if address.len() > MAX_FIELD {
        return Err(OAuthError::BadMetadata("an address is too long".into()));
    }
    let url = Url::parse(address)
        .map_err(|_| OAuthError::BadMetadata(format!("{} isn't an address", shown())))?;
    let ok_scheme =
        url.scheme() == "https" || (url.scheme() == "http" && local && is_loopback(&url));
    if !ok_scheme {
        return Err(OAuthError::NotHttps(shown()));
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(OAuthError::BadMetadata(format!(
            "{} has a user, password or fragment",
            shown()
        )));
    }
    Ok(url)
}

/// Whether `url`'s host is this Mac.
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Whether the resource `resource` names covers `server`: the same scheme, host and port, and a
/// path that is the server's or a whole-segment start of it. Case in the scheme and host, and a
/// trailing slash, don't matter.
fn covers(resource: &str, server: &Url) -> bool {
    let Ok(resource) = Url::parse(resource) else {
        return false;
    };
    if resource.scheme() != server.scheme()
        || resource.host_str() != server.host_str()
        || resource.port_or_known_default() != server.port_or_known_default()
        || resource.fragment().is_some()
    {
        return false;
    }
    let theirs = resource.path().trim_end_matches('/');
    let ours = server.path().trim_end_matches('/');
    theirs.is_empty()
        || ours == theirs
        || ours
            .strip_prefix(theirs)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The JSON object at `url`: `None` when there's nothing there (any status but 200, or the
/// address couldn't be reached), an error when what's there can't be used.
async fn fetch_json(fetch: &dyn Fetch, url: &str) -> Result<Option<Value>, OAuthError> {
    let Ok(fetched) = fetch.get(url).await else {
        // Unreachable is the same as absent: the next address in the spec's order is tried.
        return Ok(None);
    };
    if fetched.status != 200 {
        return Ok(None);
    }
    if fetched.body.len() > MAX_METADATA {
        return Err(OAuthError::BadMetadata(format!(
            "the document at {} is too big",
            short(url)
        )));
    }
    match serde_json::from_slice::<Value>(&fetched.body) {
        Ok(doc @ Value::Object(_)) => Ok(Some(doc)),
        Ok(_) | Err(_) => Err(OAuthError::BadMetadata(format!(
            "the document at {} isn't a JSON object",
            short(url)
        ))),
    }
}

/// A string field, bounded.
fn text(doc: &Value, field: &str) -> Option<String> {
    doc.get(field)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= MAX_FIELD)
        .map(str::to_owned)
}

/// A list of strings, bounded; anything else in it is left out.
fn strings(doc: &Value, field: &str) -> Vec<String> {
    doc.get(field)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= MAX_FIELD)
                .take(MAX_SCOPES)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// An address for an error: printable ASCII only, at most 200 characters.
fn short(address: &str) -> String {
    address
        .chars()
        .filter(|c| c.is_ascii_graphic())
        .take(200)
        .collect()
}
