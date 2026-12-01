//! Finding where to sign in to a remote MCP server (M5 item 6; ADR-019; TP-MCP-80..85). The
//! server's 401 may name its Protected Resource Metadata (RFC 9728) in `WWW-Authenticate`; else
//! Corral tries the well-known addresses in the spec's order. That metadata names authorization
//! servers, each described at well-known addresses (RFC 8414, OpenID Connect Discovery), used only
//! when its `issuer` is exactly the one asked for and it offers PKCE `S256`. Everything fetched is
//! untrusted: bounded, and never quoted in an error.

use corral_tools::BoxFuture;
use corral_tools::mcp::oauth::{Challenge, Fetch, Fetched, OAuthError, discover};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

const SERVER: &str = "https://mcp.example.com/mcp";
const ISSUER: &str = "https://auth.example.com";

/// Answers GETs from a map of address → (status, body), and records each address asked for.
#[derive(Default)]
struct FakeFetch {
    pages: HashMap<String, (u16, Vec<u8>)>,
    asked: Mutex<Vec<String>>,
}

impl FakeFetch {
    fn with(mut self, url: &str, body: Value) -> Self {
        self.pages
            .insert(url.to_owned(), (200, body.to_string().into_bytes()));
        self
    }

    fn raw(mut self, url: &str, status: u16, body: &[u8]) -> Self {
        self.pages.insert(url.to_owned(), (status, body.to_vec()));
        self
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("asked").clone()
    }
}

impl Fetch for FakeFetch {
    fn get(&self, url: &str) -> BoxFuture<'static, Result<Fetched, String>> {
        self.asked.lock().expect("asked").push(url.to_owned());
        let (status, body) = self
            .pages
            .get(url)
            .cloned()
            .unwrap_or((404, b"not found".to_vec()));
        Box::pin(async move { Ok(Fetched { status, body }) })
    }
}

fn resource_metadata(resource: &str) -> Value {
    json!({
        "resource": resource,
        "authorization_servers": [ISSUER],
        "scopes_supported": ["notes:read", "notes:write"],
    })
}

fn auth_metadata(issuer: &str) -> Value {
    json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/authorize"),
        "token_endpoint": format!("{issuer}/token"),
        "registration_endpoint": format!("{issuer}/register"),
        "code_challenge_methods_supported": ["S256"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
        "scopes_supported": ["notes:read", "notes:write", "offline_access"],
    })
}

/// A server whose metadata is at the path-inserted well-known address, with a plain issuer.
fn usual() -> FakeFetch {
    FakeFetch::default()
        .with(
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
            resource_metadata(SERVER),
        )
        .with(
            "https://auth.example.com/.well-known/oauth-authorization-server",
            auth_metadata(ISSUER),
        )
}

// ---- TP-MCP-80: the 401's challenge -------------------------------------------------------

#[test]
fn tp_mcp_80_a_bearer_challenge_is_read_with_its_parameters() {
    let challenge = Challenge::parse(
        r#"Bearer resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource", scope="files:read files:write", error="insufficient_scope""#,
    )
    .expect("a bearer challenge");
    assert_eq!(
        challenge.resource_metadata.as_deref(),
        Some("https://mcp.example.com/.well-known/oauth-protected-resource")
    );
    assert_eq!(challenge.scope.as_deref(), Some("files:read files:write"));
    assert_eq!(challenge.error.as_deref(), Some("insufficient_scope"));
}

#[test]
fn tp_mcp_80_other_schemes_quoting_and_case_are_handled() {
    let challenge = Challenge::parse(
        r#"Basic realm="a, b", BEARER Scope="x \"y\"", resource_metadata=https://m.example.com/rm"#,
    )
    .expect("bearer after basic");
    assert_eq!(challenge.scope.as_deref(), Some(r#"x "y""#));
    assert_eq!(
        challenge.resource_metadata.as_deref(),
        Some("https://m.example.com/rm")
    );
    assert_eq!(Challenge::parse(r#"Basic realm="x""#), None, "no bearer");
    assert_eq!(Challenge::parse("Bearer"), Some(Challenge::default()));
    let long = format!("Bearer scope=\"{}\"", "a".repeat(20_000));
    assert_eq!(Challenge::parse(&long), None, "too long to be a challenge");
}

// ---- TP-MCP-81: finding the Protected Resource Metadata -----------------------------------

#[tokio::test]
async fn tp_mcp_81_the_challenge_s_metadata_address_comes_first() {
    let fetch = FakeFetch::default()
        .with("https://mcp.example.com/meta", resource_metadata(SERVER))
        .with(
            "https://auth.example.com/.well-known/oauth-authorization-server",
            auth_metadata(ISSUER),
        );
    let challenge = Challenge {
        resource_metadata: Some("https://mcp.example.com/meta".into()),
        ..Challenge::default()
    };
    let found = discover(&fetch, SERVER, Some(&challenge))
        .await
        .expect("found");
    assert_eq!(found.resource, SERVER);
    assert_eq!(found.server.issuer, ISSUER);
    assert_eq!(fetch.asked()[0], "https://mcp.example.com/meta");
}

#[tokio::test]
async fn tp_mcp_81_else_the_well_known_addresses_in_order() {
    let fetch = FakeFetch::default()
        .with(
            "https://mcp.example.com/.well-known/oauth-protected-resource",
            resource_metadata("https://mcp.example.com"),
        )
        .with(
            "https://auth.example.com/.well-known/oauth-authorization-server",
            auth_metadata(ISSUER),
        );
    let found = discover(&fetch, SERVER, None).await.expect("found");
    assert_eq!(
        found.resource, "https://mcp.example.com",
        "the root covers /mcp"
    );
    assert_eq!(
        &fetch.asked()[..2],
        [
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
            "https://mcp.example.com/.well-known/oauth-protected-resource",
        ]
    );

    let at_root = FakeFetch::default();
    let err = discover(&at_root, "https://mcp.example.com", None)
        .await
        .expect_err("nothing there");
    assert!(matches!(err, OAuthError::NoMetadata(_)), "{err:?}");
    assert_eq!(
        at_root.asked(),
        ["https://mcp.example.com/.well-known/oauth-protected-resource"],
        "a server at the root has one address to try"
    );
}

#[tokio::test]
async fn tp_mcp_81_a_challenge_address_that_isnt_https_is_refused() {
    let challenge = Challenge {
        resource_metadata: Some("http://mcp.example.com/meta".into()),
        ..Challenge::default()
    };
    let fetch = usual();
    let err = discover(&fetch, SERVER, Some(&challenge))
        .await
        .expect_err("plain http");
    assert!(matches!(err, OAuthError::NotHttps(_)), "{err:?}");
    assert!(fetch.asked().is_empty(), "nothing fetched");
}

// ---- TP-MCP-82: what the resource metadata must say --------------------------------------

#[tokio::test]
async fn tp_mcp_82_the_resource_must_cover_the_server_s_address() {
    for resource in [
        "https://other.example.com/mcp",
        "https://mcp.example.com/other",
        "https://mcp.example.com/mc",
        "http://mcp.example.com/mcp",
    ] {
        let fetch = FakeFetch::default()
            .with(
                "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
                resource_metadata(resource),
            )
            .with(
                "https://auth.example.com/.well-known/oauth-authorization-server",
                auth_metadata(ISSUER),
            );
        let err = discover(&fetch, SERVER, None).await.expect_err(resource);
        assert!(
            matches!(err, OAuthError::BadMetadata(_)),
            "{resource}: {err:?}"
        );
    }
    let fetch = FakeFetch::default()
        .with(
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
            resource_metadata("HTTPS://MCP.Example.com/mcp/"),
        )
        .with(
            "https://auth.example.com/.well-known/oauth-authorization-server",
            auth_metadata(ISSUER),
        );
    discover(&fetch, SERVER, None)
        .await
        .expect("case and a trailing slash don't matter");
}

#[tokio::test]
async fn tp_mcp_82_no_authorization_server_or_a_plain_http_one_is_refused() {
    let none = FakeFetch::default().with(
        "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
        json!({"resource": SERVER, "authorization_servers": []}),
    );
    assert!(matches!(
        discover(&none, SERVER, None).await,
        Err(OAuthError::BadMetadata(_))
    ));
    let plain = FakeFetch::default().with(
        "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
        json!({"resource": SERVER, "authorization_servers": ["http://auth.example.com"]}),
    );
    assert!(matches!(
        discover(&plain, SERVER, None).await,
        Err(OAuthError::NotHttps(_))
    ));
}

// ---- TP-MCP-83: finding the authorization server's metadata -------------------------------

#[tokio::test]
async fn tp_mcp_83_an_issuer_with_a_path_is_looked_up_in_the_spec_s_order() {
    let issuer = "https://auth.example.com/tenant1";
    let fetch = FakeFetch::default()
        .with(
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
            json!({"resource": SERVER, "authorization_servers": [issuer]}),
        )
        .with(
            "https://auth.example.com/tenant1/.well-known/openid-configuration",
            auth_metadata(issuer),
        );
    let found = discover(&fetch, SERVER, None).await.expect("found");
    assert_eq!(found.server.issuer, issuer);
    assert_eq!(
        &fetch.asked()[1..],
        [
            "https://auth.example.com/.well-known/oauth-authorization-server/tenant1",
            "https://auth.example.com/.well-known/openid-configuration/tenant1",
            "https://auth.example.com/tenant1/.well-known/openid-configuration",
        ]
    );
}

#[tokio::test]
async fn tp_mcp_83_an_issuer_without_a_path_tries_oauth_then_openid() {
    let fetch = FakeFetch::default()
        .with(
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
            resource_metadata(SERVER),
        )
        .with(
            "https://auth.example.com/.well-known/openid-configuration",
            auth_metadata(ISSUER),
        );
    discover(&fetch, SERVER, None).await.expect("found");
    assert_eq!(
        &fetch.asked()[1..],
        [
            "https://auth.example.com/.well-known/oauth-authorization-server",
            "https://auth.example.com/.well-known/openid-configuration",
        ]
    );
}

#[tokio::test]
async fn tp_mcp_83_metadata_whose_issuer_isn_t_the_one_asked_for_is_never_used() {
    let fetch = FakeFetch::default()
        .with(
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
            resource_metadata(SERVER),
        )
        .with(
            "https://auth.example.com/.well-known/oauth-authorization-server",
            auth_metadata("https://honest.example.com"),
        );
    let err = discover(&fetch, SERVER, None).await.expect_err("mix-up");
    assert!(matches!(err, OAuthError::BadMetadata(_)), "{err:?}");
    assert!(
        !err.to_string().contains("honest"),
        "the server's words stay out: {err}"
    );
}

#[tokio::test]
async fn tp_mcp_83_the_next_listed_authorization_server_is_tried() {
    let fetch = FakeFetch::default()
        .with(
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
            json!({"resource": SERVER,
                   "authorization_servers": ["https://down.example.com", ISSUER]}),
        )
        .with(
            "https://auth.example.com/.well-known/oauth-authorization-server",
            auth_metadata(ISSUER),
        );
    let found = discover(&fetch, SERVER, None).await.expect("found");
    assert_eq!(found.server.issuer, ISSUER);
}

// ---- TP-MCP-84: PKCE and HTTPS endpoints --------------------------------------------------

#[tokio::test]
async fn tp_mcp_84_no_pkce_s256_means_no_sign_in() {
    for methods in [None, Some(json!(["plain"]))] {
        let mut meta = auth_metadata(ISSUER);
        match &methods {
            Some(m) => meta["code_challenge_methods_supported"] = m.clone(),
            None => {
                meta.as_object_mut()
                    .expect("object")
                    .remove("code_challenge_methods_supported");
            }
        }
        let fetch = FakeFetch::default()
            .with(
                "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
                resource_metadata(SERVER),
            )
            .with(
                "https://auth.example.com/.well-known/oauth-authorization-server",
                meta,
            );
        let err = discover(&fetch, SERVER, None).await.expect_err("no PKCE");
        assert!(matches!(err, OAuthError::NoPkce(_)), "{methods:?}: {err:?}");
    }
}

#[tokio::test]
async fn tp_mcp_84_endpoints_must_be_https() {
    for field in [
        "authorization_endpoint",
        "token_endpoint",
        "registration_endpoint",
    ] {
        let mut meta = auth_metadata(ISSUER);
        meta[field] = json!("http://auth.example.com/x");
        let fetch = FakeFetch::default()
            .with(
                "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
                resource_metadata(SERVER),
            )
            .with(
                "https://auth.example.com/.well-known/oauth-authorization-server",
                meta,
            );
        let err = discover(&fetch, SERVER, None).await.expect_err(field);
        assert!(matches!(err, OAuthError::NotHttps(_)), "{field}: {err:?}");
    }
}

#[tokio::test]
async fn tp_mcp_84_a_server_on_this_mac_may_use_plain_http_throughout() {
    let local = "http://127.0.0.1:8931/mcp";
    let issuer = "http://127.0.0.1:8932";
    let fetch = FakeFetch::default()
        .with(
            "http://127.0.0.1:8931/.well-known/oauth-protected-resource/mcp",
            json!({"resource": local, "authorization_servers": [issuer]}),
        )
        .with(
            "http://127.0.0.1:8932/.well-known/oauth-authorization-server",
            auth_metadata(issuer),
        );
    let found = discover(&fetch, local, None).await.expect("found");
    assert_eq!(found.server.token_endpoint, "http://127.0.0.1:8932/token");
}

// ---- TP-MCP-85: what discovery gives the sign-in -----------------------------------------

#[tokio::test]
async fn tp_mcp_85_scopes_come_from_the_challenge_else_the_resource_metadata() {
    let fetch = usual();
    let found = discover(&fetch, SERVER, None).await.expect("found");
    assert_eq!(found.scopes, ["notes:read", "notes:write"]);
    assert!(found.server.client_id_metadata_document_supported);
    assert!(found.server.iss_parameter_supported);
    assert_eq!(
        found.server.registration_endpoint.as_deref(),
        Some("https://auth.example.com/register")
    );
    assert_eq!(
        found.server.authorization_endpoint,
        "https://auth.example.com/authorize"
    );

    let challenge = Challenge {
        scope: Some("notes:read".into()),
        ..Challenge::default()
    };
    let found = discover(&usual(), SERVER, Some(&challenge))
        .await
        .expect("found");
    assert_eq!(found.scopes, ["notes:read"], "the challenge's scopes win");
}

#[tokio::test]
async fn tp_mcp_85_metadata_that_isn_t_json_or_is_too_big_is_refused_without_quoting_it() {
    let secretish = "sk-live-Hh29dQ"; // gitleaks:allow (made-up)
    let fetch = FakeFetch::default().raw(
        "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
        200,
        format!("<html>{secretish}</html>").as_bytes(),
    );
    let err = discover(&fetch, SERVER, None).await.expect_err("not json");
    assert!(matches!(err, OAuthError::BadMetadata(_)), "{err:?}");
    assert!(!err.to_string().contains(secretish), "{err}");

    let big = vec![b' '; 2 * 1024 * 1024];
    let fetch = FakeFetch::default().raw(
        "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
        200,
        &big,
    );
    let err = discover(&fetch, SERVER, None).await.expect_err("too big");
    assert!(matches!(err, OAuthError::BadMetadata(_)), "{err:?}");
}
