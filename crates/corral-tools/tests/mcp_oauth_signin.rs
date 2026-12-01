//! Signing in end to end (M5 item 6; ADR-019; TP-MCP-92..94): the loopback callback and the
//! whole sign-in. Corral listens on 127.0.0.1, on a port the system picks, for one sign-in; only
//! `GET /callback` with this sign-in's `state` ends the wait, so a stale tab or another page
//! can't; every answer is a static page with no script; the listener closes when it's done.
//! These tests use a real loopback socket and a fake sign-in service; nothing leaves this Mac.

use corral_tools::BoxFuture;
use corral_tools::mcp::oauth::{
    AuthServer, CLIENT_ID_METADATA, Callback, Discovered, Fetch, Fetched, OAuthError,
    authorization_request, sign_in,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const SERVER: &str = "https://mcp.example.com/mcp";
const ISSUER: &str = "https://auth.example.com";
const ACCESS: &str = "access-Zq4wNb8tE"; // gitleaks:allow (made-up)

fn found() -> Discovered {
    Discovered {
        resource: SERVER.into(),
        server: AuthServer {
            issuer: ISSUER.into(),
            authorization_endpoint: format!("{ISSUER}/authorize"),
            token_endpoint: format!("{ISSUER}/token"),
            registration_endpoint: None,
            client_id_metadata_document_supported: true,
            iss_parameter_supported: true,
            scopes_supported: Vec::new(),
        },
        scopes: Vec::new(),
    }
}

/// A raw GET to this Mac, as a browser following the redirect would send it. The status and
/// the whole answer, or `None` when nothing is listening.
async fn get(port: u16, target: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let request = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.ok()?;
    let status = answer.split(' ').nth(1)?.parse().ok()?;
    Some((status, answer))
}

fn param(url: &str, key: &str) -> String {
    url::Url::parse(url)
        .expect("url")
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .expect(key)
}

fn port_of(redirect: &str) -> u16 {
    url::Url::parse(redirect)
        .expect("url")
        .port()
        .expect("port")
}

// ---- TP-MCP-92: the loopback callback -----------------------------------------------------

#[tokio::test]
async fn tp_mcp_92_only_this_sign_in_s_callback_ends_the_wait() {
    let callback = Callback::bind().await.expect("listening");
    let redirect = callback.redirect_uri();
    assert!(redirect.starts_with("http://127.0.0.1:"), "{redirect}");
    assert!(redirect.ends_with("/callback"), "{redirect}");
    let port = port_of(&redirect);
    let (auth_url, pending) =
        authorization_request(&found(), CLIENT_ID_METADATA, &redirect).expect("url");
    let state = param(&auth_url, "state");

    let waiting =
        tokio::spawn(async move { callback.wait(&pending, Duration::from_secs(10)).await });

    let (status, page) = get(port, "/favicon.ico").await.expect("answered");
    assert_eq!(status, 404);
    assert!(page.contains("default-src 'none'"), "{page}");
    let (status, page) = get(port, "/callback?code=x&state=stale")
        .await
        .expect("answered");
    assert_eq!(status, 400);
    assert!(page.contains("out of date"), "{page}");
    assert!(
        !waiting.is_finished(),
        "a stale tab doesn't end the sign-in"
    );

    let target =
        format!("/callback?code=the-code&state={state}&iss=https%3A%2F%2Fauth.example.com");
    let (status, page) = get(port, &target).await.expect("answered");
    assert_eq!(status, 200);
    assert!(page.contains("close this tab"), "{page}");
    assert!(!page.contains("<script"), "{page}");
    assert!(page.contains("Cache-Control: no-store"), "{page}");
    let code = waiting.await.expect("joined").expect("a code");
    assert_eq!(code, "the-code");
    assert!(
        get(port, "/callback").await.is_none(),
        "the listener is closed"
    );
}

#[tokio::test]
async fn tp_mcp_92_an_answer_from_the_wrong_issuer_ends_the_sign_in() {
    let callback = Callback::bind().await.expect("listening");
    let redirect = callback.redirect_uri();
    let port = port_of(&redirect);
    let (auth_url, pending) =
        authorization_request(&found(), CLIENT_ID_METADATA, &redirect).expect("url");
    let state = param(&auth_url, "state");
    let waiting =
        tokio::spawn(async move { callback.wait(&pending, Duration::from_secs(10)).await });
    let target = format!("/callback?code=c&state={state}&iss=https%3A%2F%2Fevil.example.com");
    let (status, page) = get(port, &target).await.expect("answered");
    assert_eq!(status, 400);
    assert!(page.contains("didn't finish"), "{page}");
    assert_eq!(waiting.await.expect("joined"), Err(OAuthError::Untrusted));
}

#[tokio::test]
async fn tp_mcp_92_no_answer_in_time_ends_the_sign_in() {
    let callback = Callback::bind().await.expect("listening");
    let redirect = callback.redirect_uri();
    let (_, pending) = authorization_request(&found(), CLIENT_ID_METADATA, &redirect).expect("url");
    let err = callback
        .wait(&pending, Duration::from_millis(200))
        .await
        .expect_err("timed out");
    assert_eq!(err, OAuthError::TimedOut);
    assert!(
        get(port_of(&redirect), "/callback").await.is_none(),
        "closed"
    );
}

// ---- TP-MCP-93/94: the whole sign-in ------------------------------------------------------

/// A sign-in service and MCP server: metadata by GET, tokens by POST, and the 401's challenge.
struct Service {
    pages: HashMap<String, Value>,
    challenge: Option<String>,
    token_posts: Mutex<Vec<String>>,
}

impl Service {
    fn new(challenge: Option<String>) -> Arc<Self> {
        let mut pages = HashMap::new();
        pages.insert(
            "https://mcp.example.com/meta".to_owned(),
            json!({"resource": SERVER, "authorization_servers": [ISSUER],
                   "scopes_supported": ["notes:read"]}),
        );
        pages.insert(
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp".to_owned(),
            json!({"resource": SERVER, "authorization_servers": [ISSUER]}),
        );
        pages.insert(
            "https://auth.example.com/.well-known/oauth-authorization-server".to_owned(),
            json!({"issuer": ISSUER,
                   "authorization_endpoint": format!("{ISSUER}/authorize"),
                   "token_endpoint": format!("{ISSUER}/token"),
                   "code_challenge_methods_supported": ["S256"],
                   "client_id_metadata_document_supported": true,
                   "authorization_response_iss_parameter_supported": true}),
        );
        Arc::new(Self {
            pages,
            challenge,
            token_posts: Mutex::new(Vec::new()),
        })
    }
}

impl Fetch for Service {
    fn get(&self, url: &str) -> BoxFuture<'static, Result<Fetched, String>> {
        let page = self.pages.get(url).cloned();
        Box::pin(async move {
            Ok(match page {
                Some(page) => Fetched {
                    status: 200,
                    body: page.to_string().into_bytes(),
                },
                None => Fetched {
                    status: 404,
                    body: Vec::new(),
                },
            })
        })
    }

    fn post(
        &self,
        _url: &str,
        _content_type: &str,
        body: Vec<u8>,
    ) -> BoxFuture<'static, Result<Fetched, String>> {
        self.token_posts
            .lock()
            .expect("posts")
            .push(String::from_utf8(body).expect("utf-8"));
        let reply = json!({"access_token": ACCESS, "token_type": "Bearer", "expires_in": 3600});
        Box::pin(async move {
            Ok(Fetched {
                status: 200,
                body: reply.to_string().into_bytes(),
            })
        })
    }

    fn challenge(&self, url: &str) -> BoxFuture<'static, Result<Option<String>, String>> {
        assert_eq!(url, SERVER, "the 401 comes from the server itself");
        let challenge = self.challenge.clone();
        Box::pin(async move { Ok(challenge) })
    }
}

/// A browser that follows the authorization URL straight back to Corral, as if the user
/// approved, and remembers the URL it was given.
fn approving_browser(
    opened: Arc<Mutex<Vec<String>>>,
) -> impl Fn(&str) -> Result<(), String> + Send + Sync {
    move |url: &str| {
        opened.lock().expect("opened").push(url.to_owned());
        let redirect = param(url, "redirect_uri");
        let state = param(url, "state");
        let port = port_of(&redirect);
        tokio::spawn(async move {
            let target =
                format!("/callback?code=granted&state={state}&iss=https%3A%2F%2Fauth.example.com");
            get(port, &target).await
        });
        Ok(())
    }
}

#[tokio::test]
async fn tp_mcp_93_signing_in_follows_the_challenge_to_tokens() {
    let service = Service::new(Some(
        r#"Bearer resource_metadata="https://mcp.example.com/meta", scope="notes:read""#.into(),
    ));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let browser = approving_browser(Arc::clone(&opened));
    let signed = sign_in(service.as_ref(), SERVER, &browser, Duration::from_secs(10))
        .await
        .expect("signed in");
    assert_eq!(signed.access_token(), ACCESS);
    assert_eq!(signed.issuer, ISSUER);
    assert_eq!(signed.resource, SERVER);
    assert_eq!(signed.scopes, ["notes:read"]);
    assert!(signed.expires_at.is_some());

    let opened = opened.lock().expect("opened").clone();
    assert_eq!(opened.len(), 1, "the browser opened once");
    assert!(opened[0].starts_with("https://auth.example.com/authorize?"));
    let redirect = param(&opened[0], "redirect_uri");
    let posts = service.token_posts.lock().expect("posts").clone();
    let sent: HashMap<String, String> = url::form_urlencoded::parse(posts[0].as_bytes())
        .into_owned()
        .collect();
    assert_eq!(sent["code"], "granted");
    assert_eq!(sent["redirect_uri"], redirect, "the same loopback address");
}

#[tokio::test]
async fn tp_mcp_93_without_a_challenge_the_well_known_metadata_is_used() {
    let service = Service::new(None);
    let browser = approving_browser(Arc::new(Mutex::new(Vec::new())));
    let signed = sign_in(service.as_ref(), SERVER, &browser, Duration::from_secs(10))
        .await
        .expect("signed in");
    assert_eq!(signed.access_token(), ACCESS);
    assert!(signed.scopes.is_empty());
}

#[tokio::test]
async fn tp_mcp_94_a_browser_that_won_t_open_ends_the_sign_in() {
    let service = Service::new(None);
    let broken = |_: &str| -> Result<(), String> { Err("no browser".into()) };
    let err = sign_in(service.as_ref(), SERVER, &broken, Duration::from_secs(10))
        .await
        .expect_err("no browser");
    assert!(matches!(err, OAuthError::Browser(_)), "{err:?}");
    assert!(service.token_posts.lock().expect("posts").is_empty());
}

#[tokio::test]
async fn tp_mcp_94_a_user_who_never_comes_back_ends_the_sign_in() {
    let service = Service::new(None);
    let idle = |_: &str| -> Result<(), String> { Ok(()) };
    let err = sign_in(service.as_ref(), SERVER, &idle, Duration::from_millis(200))
        .await
        .expect_err("never came back");
    assert_eq!(err, OAuthError::TimedOut);
}
