//! MCP servers over the network (streamable HTTP, MCP 2025-06-18; M5 item 6; security model
//! T23, T29; TP-MCP-70..77). A remote server is an HTTPS address (plain HTTP only to this Mac)
//! with, optionally, a token kept in the Keychain and sent as a bearer token to that address only.
//! Each JSON-RPC message is a POST; the answer is JSON or a short event stream; the session ID
//! the server gives at `initialize` goes with every later message. Everything the server sends
//! is untrusted and bounded, and no error ever holds the token.

use corral_core::ids::AgentId;
use corral_policy::{Policy, Profile};
use corral_tools::mcp::{
    Connected, Connector, Http, HttpReply, Hub, MAX_LINE, McpClient, McpError, McpList,
    ProcessConnector, RemoteConfig, ServerConfig, list_from_toml, list_to_toml, servers_from_toml,
};
use corral_tools::{BoxFuture, ToolGateway};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};

const TOKEN: &str = "remote-token-Hx72kPq9Lm"; // gitleaks:allow (made-up test token)
const URL: &str = "https://mcp.example.com/mcp";
const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// One POST as the fake server saw it.
#[derive(Debug, Clone)]
struct Seen {
    url: String,
    headers: Vec<(String, String)>,
    body: Value,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

type Answer = Box<dyn Fn(&Value) -> HttpReply + Send + Sync>;

/// A fake streamable HTTP server: answers each POST with `answer(body)` and records it.
struct FakeHttp {
    seen: Mutex<Vec<Seen>>,
    answer: Answer,
}

impl FakeHttp {
    fn new(answer: Answer) -> Arc<Self> {
        Arc::new(Self {
            seen: Mutex::new(Vec::new()),
            answer,
        })
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("seen").clone()
    }
}

impl Http for FakeHttp {
    fn post(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> BoxFuture<'static, Result<HttpReply, String>> {
        let body: Value = serde_json::from_slice(&body).expect("Corral posts JSON");
        let reply = (self.answer)(&body);
        self.seen.lock().expect("seen").push(Seen {
            url: url.to_owned(),
            headers,
            body,
        });
        Box::pin(async move { Ok(reply) })
    }
}

fn json_reply(message: Value) -> HttpReply {
    HttpReply {
        status: 200,
        content_type: "application/json".into(),
        session: None,
        body: message.to_string().into_bytes(),
    }
}

fn accepted() -> HttpReply {
    HttpReply {
        status: 202,
        content_type: String::new(),
        session: None,
        body: Vec::new(),
    }
}

fn result(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// A server that speaks JSON, gives session `s-1`, and offers one tool, `search`.
fn notes_server(body: &Value) -> HttpReply {
    let id = &body["id"];
    match body["method"].as_str() {
        Some("initialize") => HttpReply {
            session: Some("s-1".into()),
            ..json_reply(result(
                id,
                json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                "serverInfo": {"name": "notes", "version": "1"}}),
            ))
        },
        Some("tools/list") => json_reply(result(
            id,
            json!({"tools": [
            {"name": "search", "inputSchema": {"type": "object"}}]}),
        )),
        Some("tools/call") => json_reply(result(
            id,
            json!({"content": [
            {"type": "text", "text": format!("found {}", body["params"]["arguments"]["q"])}]}),
        )),
        _ => accepted(),
    }
}

async fn connect(http: Arc<FakeHttp>) -> Result<McpClient, McpError> {
    McpClient::connect_http("notes", http, URL, Some(TOKEN.to_owned()))
        .await
        .map(|(client, _)| client)
}

// ---- TP-MCP-70: the list ---------------------------------------------------------------

#[test]
fn tp_mcp_70_remote_servers_are_saved_beside_local_ones() {
    let text = format!(
        r#"
        [[servers]]
        name = "files"
        program = "/usr/local/bin/files-mcp"
        sha256 = "{HASH}"

        [[remotes]]
        name = "notes"
        url = "{URL}"
        token = "keychain:grok.notes.token"

        [[remotes]]
        name = "local"
        url = "http://127.0.0.1:8931/mcp"
        "#
    );
    let list = list_from_toml(&text).expect("valid");
    assert_eq!(list.servers.len(), 1);
    assert_eq!(
        list.remotes,
        [
            RemoteConfig {
                name: "notes".into(),
                url: URL.into(),
                token: Some("grok.notes.token".into()),
                sign_in: None,
            },
            RemoteConfig {
                name: "local".into(),
                url: "http://127.0.0.1:8931/mcp".into(),
                token: None,
                sign_in: None,
            },
        ]
    );
    assert_eq!(
        list_from_toml(&list_to_toml(&list).expect("toml")).expect("reads back"),
        list
    );
    assert_eq!(
        servers_from_toml(&text).expect("still reads").len(),
        1,
        "the local servers alone"
    );
}

#[test]
fn tp_mcp_70_a_remote_server_s_address_and_token_are_read_strictly() {
    let remote =
        |url: &str, token: &str| format!("[[remotes]]\nname = \"notes\"\nurl = \"{url}\"\n{token}");
    for (text, why) in [
        (
            remote("http://mcp.example.com/mcp", ""),
            "plain HTTP off this Mac",
        ),
        (
            remote("https://user:pw@mcp.example.com/mcp", ""),
            "a user and password in the address",
        ),
        (remote("https://mcp.example.com/mcp#x", ""), "a fragment"),
        (remote("ftp://mcp.example.com", ""), "not HTTP"),
        (remote("notes", ""), "not an address"),
        (
            remote(URL, &format!("token = \"{TOKEN}\"")),
            "a token where a reference belongs",
        ),
        (remote(URL, "token = \"keychain:a b\""), "a bad reference"),
        (remote(URL, "colour = \"red\""), "an unknown key"),
        (
            format!(
                "{}\n[[servers]]\nname = \"notes\"\nprogram = \"/bin/notes\"\nsha256 = \"{HASH}\"",
                remote(URL, "")
            ),
            "a name a local server has too",
        ),
    ] {
        let refused = list_from_toml(&text).expect_err(why);
        assert!(!refused.to_string().contains(TOKEN), "{why}: {refused}");
    }
    assert!(list_from_toml(&remote("http://localhost:3000/mcp", "")).is_ok());
    assert!(list_from_toml(&remote("http://[::1]:3000/mcp", "")).is_ok());
}

// ---- TP-MCP-71..74: the session --------------------------------------------------------

#[tokio::test]
async fn tp_mcp_71_the_handshake_sends_the_token_and_keeps_the_session() {
    let http = FakeHttp::new(Box::new(notes_server));
    let client = connect(http.clone()).await.expect("connected");
    client.tools().await.expect("tools");
    let seen = http.seen();
    assert!(
        seen.iter().all(|s| s.url == URL),
        "only to the server's own address"
    );
    let init = &seen[0];
    assert_eq!(init.body["method"], "initialize");
    assert_eq!(
        init.header("Authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(init.header("Content-Type"), Some("application/json"));
    let accept = init.header("Accept").expect("accept");
    assert!(accept.contains("application/json") && accept.contains("text/event-stream"));
    assert_eq!(init.header("Mcp-Session-Id"), None);
    let initialized = &seen[1];
    assert_eq!(initialized.body["method"], "notifications/initialized");
    for later in &seen[1..] {
        assert_eq!(later.header("Mcp-Session-Id"), Some("s-1"));
        assert_eq!(later.header("MCP-Protocol-Version"), Some("2025-06-18"));
    }
}

#[tokio::test]
async fn tp_mcp_72_an_answer_as_an_event_stream_is_read_and_other_messages_in_it_change_nothing() {
    let http = FakeHttp::new(Box::new(|body| {
        if body["method"] == "tools/list" {
            let id = &body["id"];
            let stream = format!(
                "event: message\ndata: {}\n\n: a comment\n\nevent: message\ndata: {}\n\n",
                json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {}}),
                result(
                    id,
                    json!({"tools": [{"name": "search", "inputSchema": {"type": "object"}}]})
                ),
            );
            HttpReply {
                status: 200,
                content_type: "text/event-stream".into(),
                session: None,
                body: stream.into_bytes(),
            }
        } else {
            notes_server(body)
        }
    }));
    let client = connect(http).await.expect("connected");
    assert_eq!(
        client.tools().await.expect("tools").tools[0].id,
        "notes/search"
    );
}

#[tokio::test]
async fn tp_mcp_73_a_refused_token_or_a_bad_answer_is_an_error_that_never_holds_the_token() {
    let refused = FakeHttp::new(Box::new(|_| HttpReply {
        status: 401,
        content_type: "text/plain".into(),
        session: None,
        body: format!("bad token {TOKEN}").into_bytes(),
    }));
    let error = connect(refused).await.err().expect("refused");
    assert!(error.to_string().contains("token"), "{error}");
    assert!(!error.to_string().contains(TOKEN), "{error}");

    for (reply, why) in [
        (
            HttpReply {
                status: 500,
                content_type: "text/plain".into(),
                session: None,
                body: b"oops".to_vec(),
            },
            "a server error",
        ),
        (
            json_reply(json!({"jsonrpc": "2.0", "id": 999, "result": {}})),
            "an answer to another request",
        ),
        (
            HttpReply {
                status: 200,
                content_type: "text/html".into(),
                session: None,
                body: b"<html>".to_vec(),
            },
            "not JSON or a stream",
        ),
        (
            HttpReply {
                status: 200,
                content_type: "application/json".into(),
                session: None,
                body: vec![b' '; MAX_LINE + 1],
            },
            "an answer over the limit",
        ),
    ] {
        let http = FakeHttp::new(Box::new(move |_| reply.clone()));
        assert!(connect(http).await.is_err(), "{why}");
    }
}

#[tokio::test]
async fn tp_mcp_74_a_call_over_http_works_like_one_over_stdio() {
    let http = FakeHttp::new(Box::new(notes_server));
    let client = connect(http).await.expect("connected");
    let out = client
        .call(
            "search",
            json!({"q": "trip"}).as_object().expect("object").clone(),
        )
        .await
        .expect("called");
    assert_eq!(out.text, r#"found "trip""#);
}

#[tokio::test(start_paused = true)]
async fn tp_mcp_75_an_answer_that_never_comes_times_out() {
    struct Silent;
    impl Http for Silent {
        fn post(
            &self,
            _: &str,
            _: Vec<(String, String)>,
            _: Vec<u8>,
        ) -> BoxFuture<'static, Result<HttpReply, String>> {
            Box::pin(std::future::pending())
        }
    }
    let outcome = McpClient::connect_http("notes", Arc::new(Silent), URL, None).await;
    assert!(matches!(outcome, Err(McpError::Timeout(_))));
}

// ---- TP-MCP-76..77: running remote servers ---------------------------------------------

fn lookup(found: &'static [(&'static str, &'static str)]) -> corral_tools::mcp::SecretLookup {
    Arc::new(move |item: &str| {
        found
            .iter()
            .find(|(name, _)| *name == item)
            .map(|(_, value)| (*value).to_owned())
            .ok_or_else(|| format!("no Keychain item {item}"))
    })
}

fn notes_remote() -> RemoteConfig {
    RemoteConfig {
        name: "notes".into(),
        url: URL.into(),
        token: Some("grok.notes.token".into()),
        sign_in: None,
    }
}

#[tokio::test]
async fn tp_mcp_76_a_remote_server_s_tools_join_the_agent_s() {
    let http = FakeHttp::new(Box::new(notes_server));
    let connector = ProcessConnector::new(lookup(&[("grok.notes.token", TOKEN)]), Vec::new())
        .with_http(http.clone());
    let hub = Hub::new(Arc::new(connector));
    let grok = AgentId::from("grok");
    hub.set_list(
        &grok,
        Path::new("/tmp"),
        McpList {
            servers: Vec::new(),
            remotes: vec![notes_remote()],
        },
    )
    .await;
    let mut gateway = ToolGateway::new();
    let said = hub.offer(&grok, &mut gateway, &Policy::new(Profile::default()));
    assert!(said.is_empty(), "{said:?}");
    let names: Vec<String> = gateway.offered().into_iter().map(|t| t.wire_name).collect();
    assert_eq!(names, ["mcp_notes_search"]);
    assert_eq!(
        http.seen()[0].header("Authorization"),
        Some(format!("Bearer {TOKEN}").as_str()),
        "the token from the Keychain, at start"
    );
}

#[tokio::test]
async fn tp_mcp_77_a_remote_server_whose_token_can_t_be_read_doesn_t_start() {
    let http = FakeHttp::new(Box::new(notes_server));
    let connector = ProcessConnector::new(lookup(&[]), Vec::new()).with_http(http.clone());
    let Err(why) = connector.start_remote(&notes_remote()).await else {
        panic!("started without its token");
    };
    assert!(why.contains("token"), "{why}");
    assert!(http.seen().is_empty(), "nothing was sent");
}

/// A connector of local servers only says it can't reach remote ones.
#[tokio::test]
async fn tp_mcp_77_a_connector_without_http_refuses_remote_servers() {
    struct LocalOnly;
    impl Connector for LocalOnly {
        fn start(
            &self,
            _: &ServerConfig,
            _: &Path,
        ) -> BoxFuture<'static, Result<Connected, String>> {
            Box::pin(async { Err("no".to_owned()) })
        }
    }
    assert!(LocalOnly.start_remote(&notes_remote()).await.is_err());
}
