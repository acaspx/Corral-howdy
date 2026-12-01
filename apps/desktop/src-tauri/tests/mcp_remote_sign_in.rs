//! Signing in to a remote MCP server from the settings (M5 item 6; ADR-019; TP-MCP-59). The
//! user's Sign in runs the whole OAuth sign-in in the browser; the sign-in is kept in its own
//! Keychain item, `<agent>.<server>.oauth`, the list names that item, and the server restarts
//! with it. Signing out or removing the server deletes it. A server with a token has nothing to
//! sign in to. The settings say whether a server is signed in, never with a token.

use corral_core::ids::AgentId;
use corral_desktop_lib::agent_policies::PolicyEditor;
use corral_desktop_lib::mcp_servers::{KeychainSignIns, McpRemoteForm, McpServers};
use corral_secrets::{McpSecrets, MemoryMcpSecrets};
use corral_tools::BoxFuture;
use corral_tools::mcp::oauth::{Fetch, Fetched};
use corral_tools::mcp::{Connected, Connector, Hub, RemoteConfig, ServerConfig, SignIns};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const URL: &str = "https://mcp.example.com/mcp";
const ISSUER: &str = "https://auth.example.com";
const ACCESS: &str = "access-Gd5sWq9mP"; // gitleaks:allow (made-up)
const REFRESH: &str = "refresh-Lb2xVn6rT"; // gitleaks:allow (made-up)

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-mcp-sign-in-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("clear");
        }
        std::fs::create_dir_all(&path).expect("scratch");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover temp folder only costs disk space.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Records each remote start with the sign-in item it was given; never connects.
#[derive(Default)]
struct Remotes {
    started: Mutex<Vec<(String, Option<String>)>>,
}

impl Connector for Remotes {
    fn start(
        &self,
        config: &ServerConfig,
        _cwd: &Path,
    ) -> BoxFuture<'static, Result<Connected, String>> {
        let name = config.name.clone();
        Box::pin(async move { Err(format!("{name}: no local servers here")) })
    }

    fn start_remote(&self, remote: &RemoteConfig) -> BoxFuture<'static, Result<Connected, String>> {
        self.started
            .lock()
            .expect("started")
            .push((remote.name.clone(), remote.sign_in.clone()));
        Box::pin(async { Err("not connecting in this test".to_owned()) })
    }
}

/// The MCP server's metadata, its authorization server's, and a token endpoint.
struct Service;

impl Fetch for Service {
    fn get(&self, url: &str) -> BoxFuture<'static, Result<Fetched, String>> {
        let page = match url {
            "https://mcp.example.com/.well-known/oauth-protected-resource/mcp" => {
                Some(json!({"resource": URL, "authorization_servers": [ISSUER]}))
            }
            "https://auth.example.com/.well-known/oauth-authorization-server" => Some(json!({
                "issuer": ISSUER,
                "authorization_endpoint": format!("{ISSUER}/authorize"),
                "token_endpoint": format!("{ISSUER}/token"),
                "code_challenge_methods_supported": ["S256"],
                "client_id_metadata_document_supported": true,
                "authorization_response_iss_parameter_supported": true,
            })),
            _ => None,
        };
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
        _body: Vec<u8>,
    ) -> BoxFuture<'static, Result<Fetched, String>> {
        let reply: Value = json!({"access_token": ACCESS, "token_type": "Bearer",
                                  "refresh_token": REFRESH, "expires_in": 3600});
        Box::pin(async move {
            Ok(Fetched {
                status: 200,
                body: reply.to_string().into_bytes(),
            })
        })
    }
}

fn param(url: &str, key: &str) -> String {
    url::Url::parse(url)
        .expect("url")
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .expect(key)
}

/// A browser that approves at once: it follows the redirect back with a code.
fn approve(url: &str) -> Result<(), String> {
    let redirect = param(url, "redirect_uri");
    let state = param(url, "state");
    let port = url::Url::parse(&redirect)
        .expect("url")
        .port()
        .expect("port");
    tokio::spawn(async move {
        let mut stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("listening");
        let request = format!(
            "GET /callback?code=granted&state={state}&iss=https%3A%2F%2Fauth.example.com HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.expect("sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.expect("answer");
    });
    Ok(())
}

struct World {
    scratch: Scratch,
    servers: McpServers,
    secrets: Arc<MemoryMcpSecrets>,
    editor: PolicyEditor,
    remotes: Arc<Remotes>,
}

fn world() -> World {
    let scratch = Scratch::new();
    let remotes = Arc::new(Remotes::default());
    let secrets = Arc::new(MemoryMcpSecrets::default());
    let servers = McpServers::new(Hub::new(remotes.clone()), scratch.0.join("mcp-servers"))
        .with_secrets(secrets.clone());
    let editor = PolicyEditor::open(scratch.0.join("policies"));
    World {
        scratch,
        servers,
        secrets,
        editor,
        remotes,
    }
}

fn grok() -> AgentId {
    AgentId::from("grok")
}

async fn add_docs(w: &World, token: Option<&str>) {
    w.servers
        .add_remote(
            &grok(),
            &w.scratch.0,
            McpRemoteForm {
                name: "docs".into(),
                url: URL.into(),
                token: token.map(str::to_owned),
            },
        )
        .await
        .expect("added");
}

fn list_text(w: &World) -> String {
    std::fs::read_to_string(w.scratch.0.join("mcp-servers").join("grok.toml")).unwrap_or_default()
}

fn signed_in(w: &World) -> bool {
    w.servers
        .view(
            &grok(),
            "Grok",
            &w.editor.policies().load(&grok()).expect("policy"),
        )
        .remotes[0]
        .signed_in
}

#[tokio::test]
async fn tp_mcp_59_signing_in_keeps_the_sign_in_in_the_keychain_and_restarts_the_server() {
    let w = world();
    add_docs(&w, None).await;
    assert!(!signed_in(&w));

    w.servers
        .sign_in(
            &grok(),
            &w.scratch.0,
            "docs",
            &Service,
            &approve,
            Duration::from_secs(10),
        )
        .await
        .expect("signed in");

    let list = w.servers.load_list(&grok()).expect("list");
    assert_eq!(list.remotes[0].sign_in.as_deref(), Some("grok.docs.oauth"));
    assert_eq!(list.remotes[0].token, None);
    let text = list_text(&w);
    assert!(!text.contains(ACCESS) && !text.contains(REFRESH), "{text}");
    let kept = KeychainSignIns::new(w.secrets.clone())
        .get("grok.docs.oauth")
        .expect("read")
        .expect("kept");
    assert_eq!(kept.access_token(), ACCESS);
    assert!(kept.refreshable());
    assert_eq!(
        w.remotes.started.lock().expect("started").last(),
        Some(&("docs".to_owned(), Some("grok.docs.oauth".to_owned()))),
        "restarted with its sign-in"
    );
    assert!(signed_in(&w));
    let view = w.servers.view(
        &grok(),
        "Grok",
        &w.editor.policies().load(&grok()).expect("policy"),
    );
    let shown = serde_json::to_string(&view).expect("json");
    assert!(
        !shown.contains(ACCESS) && !shown.contains(REFRESH),
        "{shown}"
    );
}

#[tokio::test]
async fn tp_mcp_59_signing_out_or_removing_deletes_the_sign_in() {
    let w = world();
    add_docs(&w, None).await;
    w.servers
        .sign_in(
            &grok(),
            &w.scratch.0,
            "docs",
            &Service,
            &approve,
            Duration::from_secs(10),
        )
        .await
        .expect("signed in");
    w.servers
        .sign_out(&grok(), &w.scratch.0, "docs")
        .await
        .expect("signed out");
    assert_eq!(
        w.servers.load_list(&grok()).expect("list").remotes[0].sign_in,
        None
    );
    assert!(
        w.secrets
            .get_mcp("grok.docs.oauth")
            .expect("read")
            .is_none()
    );
    assert!(!signed_in(&w));

    w.servers
        .sign_in(
            &grok(),
            &w.scratch.0,
            "docs",
            &Service,
            &approve,
            Duration::from_secs(10),
        )
        .await
        .expect("signed in again");
    w.servers
        .remove(&grok(), &w.scratch.0, "docs")
        .await
        .expect("removed");
    assert!(
        w.secrets
            .get_mcp("grok.docs.oauth")
            .expect("read")
            .is_none()
    );
}

#[tokio::test]
async fn tp_mcp_59_a_server_with_a_token_or_none_at_all_can_t_be_signed_in_to() {
    let w = world();
    add_docs(&w, Some("docs-token-Vb7nRq")).await; // gitleaks:allow (made-up)
    let err = w
        .servers
        .sign_in(
            &grok(),
            &w.scratch.0,
            "docs",
            &Service,
            &approve,
            Duration::from_secs(10),
        )
        .await
        .expect_err("it has a token");
    assert!(err.contains("token"), "{err}");
    let err = w
        .servers
        .sign_in(
            &grok(),
            &w.scratch.0,
            "other",
            &Service,
            &approve,
            Duration::from_secs(10),
        )
        .await
        .expect_err("no such server");
    assert!(err.contains("other"), "{err}");
}

#[tokio::test]
async fn tp_mcp_59_a_sign_in_that_fails_changes_nothing() {
    let w = world();
    add_docs(&w, None).await;
    let before = list_text(&w);
    let broken = |_: &str| -> Result<(), String> { Err("no browser".into()) };
    let err = w
        .servers
        .sign_in(
            &grok(),
            &w.scratch.0,
            "docs",
            &Service,
            &broken,
            Duration::from_secs(10),
        )
        .await
        .expect_err("no browser");
    assert!(err.contains("browser"), "{err}");
    assert_eq!(list_text(&w), before);
    assert!(
        w.secrets
            .get_mcp("grok.docs.oauth")
            .expect("read")
            .is_none()
    );
}
