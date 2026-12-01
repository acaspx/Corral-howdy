//! The sign-in itself (M5 item 6; ADR-019; TP-MCP-86..91): PKCE `S256`, the authorization
//! request (Corral's client ID, the `resource` and the scopes), the answer checked (`state` and,
//! per RFC 9207, `iss`), the code exchanged for tokens and the tokens refreshed. Corral is a
//! public client: its ID is its Client ID Metadata Document's address where the server takes
//! one, else it registers as a native app. No error ever holds a token or what a server sent.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use corral_tools::BoxFuture;
use corral_tools::mcp::oauth::{
    AuthServer, CLIENT_ID_METADATA, Discovered, Fetch, Fetched, OAuthError, Pkce, SignIn,
    authorization_request, choose_client, exchange, refresh,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

const REDIRECT: &str = "http://127.0.0.1:53682/callback";
const ACCESS: &str = "access-Kd8sPq2nR"; // gitleaks:allow (made-up)
const REFRESH: &str = "refresh-Wm3vYt7cL"; // gitleaks:allow (made-up)

/// One POST as the fake server saw it.
#[derive(Debug, Clone)]
struct Posted {
    url: String,
    content_type: String,
    body: String,
}

/// How the fake server answers a POST to a URL with a body: a status and a JSON body.
type Answer = Box<dyn Fn(&str, &str) -> (u16, Value) + Send + Sync>;

/// Answers POSTs with `answer(url, body)`, and records them.
struct FakeServer {
    posted: Mutex<Vec<Posted>>,
    answer: Answer,
}

impl FakeServer {
    fn new(answer: impl Fn(&str, &str) -> (u16, Value) + Send + Sync + 'static) -> Self {
        Self {
            posted: Mutex::new(Vec::new()),
            answer: Box::new(answer),
        }
    }

    fn posted(&self) -> Vec<Posted> {
        self.posted.lock().expect("posted").clone()
    }
}

impl Fetch for FakeServer {
    fn get(&self, _url: &str) -> BoxFuture<'static, Result<Fetched, String>> {
        Box::pin(async { Err("no GETs here".to_owned()) })
    }

    fn post(
        &self,
        url: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> BoxFuture<'static, Result<Fetched, String>> {
        let body = String::from_utf8(body).expect("utf-8");
        let (status, reply) = (self.answer)(url, &body);
        self.posted.lock().expect("posted").push(Posted {
            url: url.to_owned(),
            content_type: content_type.to_owned(),
            body,
        });
        Box::pin(async move {
            Ok(Fetched {
                status,
                body: reply.to_string().into_bytes(),
            })
        })
    }
}

fn form(body: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect()
}

fn query(url: &str) -> HashMap<String, String> {
    url::Url::parse(url)
        .expect("url")
        .query_pairs()
        .into_owned()
        .collect()
}

fn server(cimd: bool, iss: bool) -> AuthServer {
    AuthServer {
        issuer: "https://auth.example.com".into(),
        authorization_endpoint: "https://auth.example.com/authorize?tenant=a".into(),
        token_endpoint: "https://auth.example.com/token".into(),
        registration_endpoint: Some("https://auth.example.com/register".into()),
        client_id_metadata_document_supported: cimd,
        iss_parameter_supported: iss,
        scopes_supported: vec!["notes:read".into()],
    }
}

fn found(cimd: bool, iss: bool) -> Discovered {
    Discovered {
        resource: "https://mcp.example.com/mcp".into(),
        server: server(cimd, iss),
        scopes: vec!["notes:read".into(), "notes:write".into()],
    }
}

fn tokens(status: u16, body: Value) -> FakeServer {
    FakeServer::new(move |_, _| (status, body.clone()))
}

// ---- TP-MCP-86: PKCE ----------------------------------------------------------------------

#[test]
fn tp_mcp_86_pkce_is_s256_of_a_fresh_verifier() {
    let pkce = Pkce::new().expect("random");
    let verifier = pkce.verifier();
    assert!((43..=128).contains(&verifier.len()), "{}", verifier.len());
    assert!(
        verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    );
    assert_eq!(
        pkce.challenge(),
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    );
    assert_ne!(Pkce::new().expect("random").verifier(), verifier);
    assert!(!format!("{pkce:?}").contains(verifier), "Debug hides it");
}

// ---- TP-MCP-87: the authorization request -------------------------------------------------

#[test]
fn tp_mcp_87_the_request_carries_pkce_state_the_resource_and_the_scopes() {
    let (url, pending) =
        authorization_request(&found(true, true), CLIENT_ID_METADATA, REDIRECT).expect("url");
    assert!(
        url.starts_with("https://auth.example.com/authorize?"),
        "{url}"
    );
    let q = query(&url);
    assert_eq!(q["tenant"], "a", "the endpoint's own query is kept");
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["client_id"], CLIENT_ID_METADATA);
    assert_eq!(q["redirect_uri"], REDIRECT);
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["resource"], "https://mcp.example.com/mcp");
    assert_eq!(q["scope"], "notes:read notes:write");
    assert!(q["state"].len() >= 22, "state is random enough");
    assert_eq!(q["code_challenge"].len(), 43);

    let (other, _) =
        authorization_request(&found(true, true), CLIENT_ID_METADATA, REDIRECT).expect("url");
    assert_ne!(
        query(&other)["state"],
        q["state"],
        "a fresh state each time"
    );

    let mut no_scopes = found(true, true);
    no_scopes.scopes.clear();
    let (url, _) = authorization_request(&no_scopes, CLIENT_ID_METADATA, REDIRECT).expect("url");
    assert!(
        !query(&url).contains_key("scope"),
        "no scope is no parameter"
    );
    assert!(
        !format!("{pending:?}").contains(&q["state"]),
        "Debug hides the state"
    );
}

#[test]
fn tp_mcp_87_corral_s_client_id_is_its_metadata_document_s_https_address() {
    let url = url::Url::parse(CLIENT_ID_METADATA).expect("a URL");
    assert_eq!(url.scheme(), "https");
    assert!(url.path().len() > 1, "it has a path");
}

// ---- TP-MCP-88: Corral's client ID --------------------------------------------------------

#[tokio::test]
async fn tp_mcp_88_the_metadata_document_where_the_server_takes_one() {
    let fake = tokens(500, json!({}));
    let id = choose_client(&fake, &server(true, true), REDIRECT)
        .await
        .expect("id");
    assert_eq!(id, CLIENT_ID_METADATA);
    assert!(fake.posted().is_empty(), "no registration");
}

#[tokio::test]
async fn tp_mcp_88_else_it_registers_as_a_native_public_client() {
    let fake = tokens(201, json!({"client_id": "dyn-123"}));
    let id = choose_client(&fake, &server(false, true), REDIRECT)
        .await
        .expect("id");
    assert_eq!(id, "dyn-123");
    let posted = fake.posted();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].url, "https://auth.example.com/register");
    assert_eq!(posted[0].content_type, "application/json");
    let sent: Value = serde_json::from_str(&posted[0].body).expect("json");
    assert_eq!(sent["application_type"], "native");
    assert_eq!(sent["token_endpoint_auth_method"], "none");
    assert_eq!(sent["redirect_uris"], json!([REDIRECT]));
    assert_eq!(
        sent["grant_types"],
        json!(["authorization_code", "refresh_token"])
    );
    assert_eq!(sent["response_types"], json!(["code"]));
    assert_eq!(sent["client_name"], "Corral");
}

#[tokio::test]
async fn tp_mcp_88_no_way_to_get_a_client_id_is_an_error() {
    let mut neither = server(false, true);
    neither.registration_endpoint = None;
    let err = choose_client(&tokens(500, json!({})), &neither, REDIRECT)
        .await
        .expect_err("no way");
    assert!(matches!(err, OAuthError::NoClient(_)), "{err:?}");

    let refused = tokens(
        400,
        json!({"error": "invalid_redirect_uri", "error_description": "nope sk-x"}),
    );
    let err = choose_client(&refused, &server(false, true), REDIRECT)
        .await
        .expect_err("refused");
    assert!(!err.to_string().contains("sk-x"), "{err}");
    let blank = tokens(201, json!({"client_secret": "s"}));
    assert!(
        choose_client(&blank, &server(false, true), REDIRECT)
            .await
            .is_err(),
        "no client_id"
    );
}

// ---- TP-MCP-89: the answer ----------------------------------------------------------------

#[test]
fn tp_mcp_89_the_answer_needs_the_state_and_the_issuer() {
    let (url, pending) =
        authorization_request(&found(true, true), CLIENT_ID_METADATA, REDIRECT).expect("url");
    let state = query(&url)["state"].clone();
    let iss = "https%3A%2F%2Fauth.example.com";

    assert_eq!(
        pending
            .code(&format!("code=abc&state={state}&iss={iss}"))
            .expect("good"),
        "abc"
    );
    for bad in [
        format!("code=abc&iss={iss}"),
        format!("code=abc&state=other&iss={iss}"),
        format!("code=abc&state={state}"),
        format!("code=abc&state={state}&iss=https%3A%2F%2Fevil.example.com"),
        format!("code=abc&state={state}&iss=https%3A%2F%2FAUTH.example.com"),
        format!("state={state}&iss={iss}"),
    ] {
        let err = pending.code(&bad).expect_err(&bad);
        assert!(matches!(err, OAuthError::Untrusted), "{bad}: {err:?}");
    }
}

#[test]
fn tp_mcp_89_without_iss_support_a_missing_iss_is_fine_but_a_wrong_one_isnt() {
    let (url, pending) =
        authorization_request(&found(true, false), CLIENT_ID_METADATA, REDIRECT).expect("url");
    let state = query(&url)["state"].clone();
    assert_eq!(
        pending
            .code(&format!("code=abc&state={state}"))
            .expect("ok"),
        "abc"
    );
    assert!(matches!(
        pending.code(&format!(
            "code=abc&state={state}&iss=https%3A%2F%2Fevil.example.com"
        )),
        Err(OAuthError::Untrusted)
    ));
}

#[test]
fn tp_mcp_89_a_refusal_says_its_code_but_never_the_server_s_words() {
    let (url, pending) =
        authorization_request(&found(true, true), CLIENT_ID_METADATA, REDIRECT).expect("url");
    let state = query(&url)["state"].clone();
    let iss = "https%3A%2F%2Fauth.example.com";
    let err = pending
        .code(&format!(
            "error=access_denied&error_description=click+evil.example&state={state}&iss={iss}"
        ))
        .expect_err("denied");
    assert_eq!(err, OAuthError::Denied("access_denied".into()));
    assert!(!err.to_string().contains("evil"), "{err}");
    let err = pending
        .code(&format!("error=made_up_code&state={state}&iss={iss}"))
        .expect_err("denied");
    assert_eq!(err, OAuthError::Denied("an error".into()));
    let err = pending
        .code(&format!(
            "error=access_denied&state={state}&iss=https%3A%2F%2Fevil.example.com"
        ))
        .expect_err("not trusted");
    assert_eq!(
        err,
        OAuthError::Untrusted,
        "a refusal from the wrong issuer isn't shown"
    );
}

// ---- TP-MCP-90: the code for tokens -------------------------------------------------------

#[tokio::test]
async fn tp_mcp_90_the_code_is_exchanged_with_the_verifier_and_the_resource() {
    let (_, pending) =
        authorization_request(&found(true, true), CLIENT_ID_METADATA, REDIRECT).expect("url");
    let fake = tokens(
        200,
        json!({"access_token": ACCESS, "token_type": "bearer", "expires_in": 3600,
               "refresh_token": REFRESH, "scope": "notes:read"}),
    );
    let signed = exchange(&fake, &pending, "the-code", 1_000)
        .await
        .expect("tokens");
    let posted = fake.posted();
    assert_eq!(posted[0].url, "https://auth.example.com/token");
    assert_eq!(posted[0].content_type, "application/x-www-form-urlencoded");
    let sent = form(&posted[0].body);
    assert_eq!(sent["grant_type"], "authorization_code");
    assert_eq!(sent["code"], "the-code");
    assert_eq!(sent["redirect_uri"], REDIRECT);
    assert_eq!(sent["client_id"], CLIENT_ID_METADATA);
    assert_eq!(sent["resource"], "https://mcp.example.com/mcp");
    assert!(sent["code_verifier"].len() >= 43);

    assert_eq!(signed.access_token(), ACCESS);
    assert_eq!(signed.expires_at, Some(4_600));
    assert_eq!(signed.issuer, "https://auth.example.com");
    assert_eq!(signed.client_id, CLIENT_ID_METADATA);
    assert!(!signed.expired(4_000));
    assert!(signed.expired(4_590), "a minute early");
    let shown = format!("{signed:?}");
    assert!(
        !shown.contains(ACCESS) && !shown.contains(REFRESH),
        "{shown}"
    );
}

#[tokio::test]
async fn tp_mcp_90_a_refused_or_odd_answer_is_an_error_without_its_contents() {
    let (_, pending) =
        authorization_request(&found(true, true), CLIENT_ID_METADATA, REDIRECT).expect("url");
    let err = exchange(
        &tokens(
            400,
            json!({"error": "invalid_grant", "error_description": "bad sk-y"}),
        ),
        &pending,
        "c",
        0,
    )
    .await
    .expect_err("refused");
    assert_eq!(err, OAuthError::TokenRefused("invalid_grant".into()));
    for odd in [
        json!({"access_token": ACCESS, "token_type": "mac"}),
        json!({"token_type": "Bearer"}),
        json!({"access_token": "", "token_type": "Bearer"}),
    ] {
        let err = exchange(&tokens(200, odd.clone()), &pending, "c", 0)
            .await
            .expect_err("odd");
        assert!(!err.to_string().contains(ACCESS), "{odd}: {err}");
    }
}

// ---- TP-MCP-91: refreshing ----------------------------------------------------------------

#[tokio::test]
async fn tp_mcp_91_a_refresh_replaces_the_tokens_and_keeps_an_unrotated_refresh_token() {
    let (_, pending) =
        authorization_request(&found(false, true), "dyn-123", REDIRECT).expect("url");
    let signed = exchange(
        &tokens(
            200,
            json!({"access_token": ACCESS, "token_type": "Bearer",
                             "refresh_token": REFRESH}),
        ),
        &pending,
        "c",
        0,
    )
    .await
    .expect("tokens");
    assert_eq!(signed.expires_at, None);

    let fake = tokens(
        200,
        json!({"access_token": "access-2", "token_type": "Bearer", "expires_in": 60,
               "refresh_token": "refresh-2"}),
    );
    let renewed = refresh(&fake, &signed, 100).await.expect("refreshed");
    let sent = form(&fake.posted()[0].body);
    assert_eq!(sent["grant_type"], "refresh_token");
    assert_eq!(sent["refresh_token"], REFRESH);
    assert_eq!(sent["client_id"], "dyn-123");
    assert_eq!(sent["resource"], "https://mcp.example.com/mcp");
    assert_eq!(renewed.access_token(), "access-2");
    assert_eq!(renewed.expires_at, Some(160));

    let unrotated = tokens(
        200,
        json!({"access_token": "access-3", "token_type": "Bearer"}),
    );
    let again = refresh(&unrotated, &renewed, 200).await.expect("refreshed");
    assert_eq!(
        form(&unrotated.posted()[0].body)["refresh_token"],
        "refresh-2"
    );
    let third = refresh(
        &tokens(200, json!({"access_token": "a4", "token_type": "Bearer"})),
        &again,
        300,
    )
    .await
    .expect("still has the refresh token");
    assert_eq!(third.access_token(), "a4");
}

#[tokio::test]
async fn tp_mcp_91_no_refresh_token_means_signing_in_again() {
    let (_, pending) =
        authorization_request(&found(true, true), CLIENT_ID_METADATA, REDIRECT).expect("url");
    let signed = exchange(
        &tokens(200, json!({"access_token": ACCESS, "token_type": "Bearer"})),
        &pending,
        "c",
        0,
    )
    .await
    .expect("tokens");
    let fake = tokens(200, json!({}));
    let err = refresh(&fake, &signed, 10)
        .await
        .expect_err("no refresh token");
    assert_eq!(err, OAuthError::SignInAgain);
    assert!(fake.posted().is_empty());
}

#[tokio::test]
async fn tp_mcp_91_a_sign_in_is_kept_as_json_and_read_back() {
    let (_, pending) =
        authorization_request(&found(true, true), CLIENT_ID_METADATA, REDIRECT).expect("url");
    let signed = exchange(
        &tokens(
            200,
            json!({"access_token": ACCESS, "token_type": "Bearer",
                             "refresh_token": REFRESH, "expires_in": 10}),
        ),
        &pending,
        "c",
        5,
    )
    .await
    .expect("tokens");
    let kept = signed.to_json().expect("json");
    let back = SignIn::from_json(&kept).expect("read back");
    assert_eq!(back, signed);
    assert!(SignIn::from_json("{not json").is_err());
}
