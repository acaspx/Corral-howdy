//! A signed-in remote MCP server (M5 item 6; ADR-019; TP-MCP-95..97). The agent's list names
//! the Keychain item its sign-in is kept in (`sign_in = "keychain:<agent>.<server>.oauth"`); at
//! start the connector reads it, refreshes an expired access token and keeps the new one, and
//! sends the access token as a bearer token. A 401 refreshes once and tries again. A sign-in
//! that's gone or can't be refreshed, or a server that wants one and has none, says to sign in.

use corral_tools::BoxFuture;
use corral_tools::mcp::oauth::{Fetch, Fetched, SignIn};
use corral_tools::mcp::{
    Connector, Http, HttpReply, ProcessConnector, RemoteConfig, SignIns, list_from_toml,
    list_to_toml,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const URL: &str = "https://mcp.example.com/mcp";
const ITEM: &str = "grok.docs.oauth";
const OLD: &str = "access-old-Tq3vMz"; // gitleaks:allow (made-up)
const NEW: &str = "access-new-Rk7pLw"; // gitleaks:allow (made-up)
const REFRESH: &str = "refresh-Hy5nXd"; // gitleaks:allow (made-up)

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_secs()
}

fn signed(access: &str, expires_at: u64, refresh: Option<&str>) -> SignIn {
    SignIn::from_json(
        &json!({
            "issuer": "https://auth.example.com",
            "token_endpoint": "https://auth.example.com/token",
            "client_id": "https://studioacas.com/corral/oauth/client.json",
            "resource": URL,
            "scopes": [],
            "access_token": access,
            "refresh_token": refresh,
            "expires_at": expires_at,
        })
        .to_string(),
    )
    .expect("a sign-in")
}

/// Sign-ins in memory, recording what was kept.
#[derive(Default)]
struct Kept(Mutex<HashMap<String, SignIn>>);

impl Kept {
    fn with(self, item: &str, sign_in: SignIn) -> Self {
        self.0
            .lock()
            .expect("kept")
            .insert(item.to_owned(), sign_in);
        self
    }

    fn get_now(&self, item: &str) -> Option<SignIn> {
        self.0.lock().expect("kept").get(item).cloned()
    }
}

impl SignIns for Kept {
    fn get(&self, item: &str) -> Result<Option<SignIn>, String> {
        Ok(self.get_now(item))
    }

    fn set(&self, item: &str, sign_in: &SignIn) -> Result<(), String> {
        self.0
            .lock()
            .expect("kept")
            .insert(item.to_owned(), sign_in.clone());
        Ok(())
    }
}

/// A token endpoint: answers refreshes with `status` and `NEW`, and counts them.
struct TokenEndpoint {
    status: u16,
    posts: Mutex<usize>,
}

impl TokenEndpoint {
    fn new(status: u16) -> Arc<Self> {
        Arc::new(Self {
            status,
            posts: Mutex::new(0),
        })
    }

    fn posts(&self) -> usize {
        *self.posts.lock().expect("posts")
    }
}

impl Fetch for TokenEndpoint {
    fn get(&self, _url: &str) -> BoxFuture<'static, Result<Fetched, String>> {
        Box::pin(async { Err("no GETs".to_owned()) })
    }

    fn post(
        &self,
        _url: &str,
        _content_type: &str,
        _body: Vec<u8>,
    ) -> BoxFuture<'static, Result<Fetched, String>> {
        *self.posts.lock().expect("posts") += 1;
        let (status, reply) = if self.status == 200 {
            (
                200,
                json!({"access_token": NEW, "token_type": "Bearer", "expires_in": 3600}),
            )
        } else {
            (self.status, json!({"error": "invalid_grant"}))
        };
        Box::pin(async move {
            Ok(Fetched {
                status,
                body: reply.to_string().into_bytes(),
            })
        })
    }
}

/// An MCP server that accepts only `accepted` as its bearer token, and records the tokens sent.
struct Server {
    accepted: String,
    sent: Mutex<Vec<Option<String>>>,
}

impl Server {
    fn accepting(token: &str) -> Arc<Self> {
        Arc::new(Self {
            accepted: token.to_owned(),
            sent: Mutex::new(Vec::new()),
        })
    }

    fn sent(&self) -> Vec<Option<String>> {
        self.sent.lock().expect("sent").clone()
    }
}

impl Http for Server {
    fn post(
        &self,
        _url: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> BoxFuture<'static, Result<HttpReply, String>> {
        let bearer = headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("authorization"))
            .and_then(|(_, v)| v.strip_prefix("Bearer "))
            .map(str::to_owned);
        self.sent.lock().expect("sent").push(bearer.clone());
        let message: Value = serde_json::from_slice(&body).expect("json");
        let reply = if bearer.as_deref() != Some(self.accepted.as_str()) {
            HttpReply {
                status: 401,
                content_type: "application/json".into(),
                session: None,
                body: Vec::new(),
            }
        } else if message.get("id").is_none() {
            HttpReply {
                status: 202,
                content_type: String::new(),
                session: None,
                body: Vec::new(),
            }
        } else {
            let result = match message["method"].as_str() {
                Some("initialize") => json!({"protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {}}, "serverInfo": {"name": "docs", "version": "1"}}),
                Some("tools/list") => json!({"tools": [{"name": "lookup",
                    "inputSchema": {"type": "object"}}]}),
                _ => json!({}),
            };
            HttpReply {
                status: 200,
                content_type: "application/json".into(),
                session: None,
                body: json!({"jsonrpc": "2.0", "id": message["id"], "result": result})
                    .to_string()
                    .into_bytes(),
            }
        };
        Box::pin(async move { Ok(reply) })
    }
}

fn remote(sign_in: Option<&str>) -> RemoteConfig {
    let mut remote = list_from_toml(&format!(
        "[[remotes]]\nname = \"docs\"\nurl = \"{URL}\"\n{}",
        sign_in.map_or(String::new(), |item| format!(
            "sign_in = \"keychain:{item}\"\n"
        ))
    ))
    .expect("list")
    .remotes;
    remote.remove(0)
}

fn connector(
    server: &Arc<Server>,
    kept: Arc<Kept>,
    tokens: &Arc<TokenEndpoint>,
) -> ProcessConnector {
    let lookup = Arc::new(|item: &str| Err(format!("no secret {item}")));
    ProcessConnector::new(lookup, Vec::new())
        .with_http(server.clone())
        .with_oauth(kept, tokens.clone())
}

// ---- TP-MCP-95: the list names the sign-in's item -----------------------------------------

#[test]
fn tp_mcp_95_a_remote_server_s_sign_in_is_a_keychain_item_in_the_list() {
    let docs = remote(Some(ITEM));
    assert_eq!(docs.sign_in.as_deref(), Some(ITEM));
    assert_eq!(docs.token, None);
    let list = list_from_toml(&format!(
        "[[remotes]]\nname = \"docs\"\nurl = \"{URL}\"\nsign_in = \"keychain:{ITEM}\"\n"
    ))
    .expect("list");
    assert_eq!(
        list_from_toml(&list_to_toml(&list).expect("toml")).expect("reads back"),
        list
    );
    let both = format!(
        "[[remotes]]\nname = \"docs\"\nurl = \"{URL}\"\ntoken = \"keychain:grok.docs.token\"\nsign_in = \"keychain:{ITEM}\"\n"
    );
    let err = list_from_toml(&both).expect_err("a token or a sign-in, not both");
    assert!(err.to_string().contains("docs"), "{err}");
    let literal = format!("[[remotes]]\nname = \"docs\"\nurl = \"{URL}\"\nsign_in = \"{OLD}\"\n");
    let err = list_from_toml(&literal).expect_err("only a Keychain reference");
    assert!(!err.to_string().contains(OLD), "{err}");
}

// ---- TP-MCP-96: connecting with a sign-in -------------------------------------------------

#[tokio::test]
async fn tp_mcp_96_the_access_token_is_sent_as_a_bearer_token() {
    let server = Server::accepting(OLD);
    let kept = Arc::new(Kept::default().with(ITEM, signed(OLD, now() + 3600, Some(REFRESH))));
    let tokens = TokenEndpoint::new(200);
    let connected = connector(&server, kept, &tokens)
        .start_remote(&remote(Some(ITEM)))
        .await
        .expect("connected");
    assert_eq!(connected.tools.tools.len(), 1);
    assert!(server.sent().iter().all(|t| t.as_deref() == Some(OLD)));
    assert_eq!(tokens.posts(), 0, "no refresh while it's fresh");
}

#[tokio::test]
async fn tp_mcp_96_an_expired_token_is_refreshed_kept_and_sent() {
    let server = Server::accepting(NEW);
    let kept = Arc::new(Kept::default().with(ITEM, signed(OLD, now() - 10, Some(REFRESH))));
    let tokens = TokenEndpoint::new(200);
    connector(&server, Arc::clone(&kept), &tokens)
        .start_remote(&remote(Some(ITEM)))
        .await
        .expect("connected");
    assert_eq!(tokens.posts(), 1);
    assert_eq!(kept.get_now(ITEM).expect("kept").access_token(), NEW);
    assert!(server.sent().iter().all(|t| t.as_deref() == Some(NEW)));
}

#[tokio::test]
async fn tp_mcp_96_a_missing_or_ended_sign_in_says_to_sign_in() {
    let server = Server::accepting(NEW);
    let tokens = TokenEndpoint::new(200);
    let err = connector(&server, Arc::new(Kept::default()), &tokens)
        .start_remote(&remote(Some(ITEM)))
        .await
        .err()
        .expect("no sign-in");
    assert!(err.contains("Sign in"), "{err}");
    assert!(server.sent().is_empty(), "nothing sent");

    let kept = Arc::new(Kept::default().with(ITEM, signed(OLD, now() - 10, Some(REFRESH))));
    let refused = TokenEndpoint::new(400);
    let err = connector(&server, Arc::clone(&kept), &refused)
        .start_remote(&remote(Some(ITEM)))
        .await
        .err()
        .expect("refresh refused");
    assert!(err.contains("Sign in again"), "{err}");
    assert!(!err.contains(OLD) && !err.contains(REFRESH), "{err}");
    assert_eq!(
        kept.get_now(ITEM).expect("kept").access_token(),
        OLD,
        "unchanged"
    );
}

// ---- TP-MCP-97: a 401 ---------------------------------------------------------------------

#[tokio::test]
async fn tp_mcp_97_a_401_refreshes_once_and_tries_again() {
    let server = Server::accepting(NEW);
    let kept = Arc::new(Kept::default().with(ITEM, signed(OLD, now() + 3600, Some(REFRESH))));
    let tokens = TokenEndpoint::new(200);
    connector(&server, Arc::clone(&kept), &tokens)
        .start_remote(&remote(Some(ITEM)))
        .await
        .expect("connected after a refresh");
    assert_eq!(tokens.posts(), 1);
    assert_eq!(server.sent()[0].as_deref(), Some(OLD));
    assert_eq!(server.sent().last().expect("sent").as_deref(), Some(NEW));
    assert_eq!(kept.get_now(ITEM).expect("kept").access_token(), NEW);

    let stubborn = Server::accepting("neither");
    let kept = Arc::new(Kept::default().with(ITEM, signed(OLD, now() + 3600, Some(REFRESH))));
    let tokens = TokenEndpoint::new(200);
    let err = connector(&stubborn, kept, &tokens)
        .start_remote(&remote(Some(ITEM)))
        .await
        .err()
        .expect("still refused");
    assert_eq!(tokens.posts(), 1, "one refresh, not a loop");
    assert!(err.contains("Sign in again"), "{err}");
}

#[tokio::test]
async fn tp_mcp_97_a_server_that_wants_a_sign_in_and_has_none_says_so() {
    let server = Server::accepting(NEW);
    let tokens = TokenEndpoint::new(200);
    let err = connector(&server, Arc::new(Kept::default()), &tokens)
        .start_remote(&remote(None))
        .await
        .err()
        .expect("401");
    assert!(err.contains("needs a sign-in"), "{err}");
    assert_eq!(tokens.posts(), 0);
}
