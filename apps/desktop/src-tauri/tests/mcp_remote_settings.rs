//! The settings for remote MCP servers (M5 item 6; security model T23, T29; TP-MCP-56..58).
//! Adding one checks its address (HTTPS, or plain HTTP only to this Mac), keeps its token in its
//! own Keychain item `<agent>.<server>.token` with only a reference in the list, and starts it.
//! Removing one stops it and deletes its token. There's no program to approve. Nothing the
//! settings show or save ever holds the token, and a refusal never repeats it.

use corral_core::ids::AgentId;
use corral_desktop_lib::agent_policies::{PolicyEditor, RuleChoice};
use corral_desktop_lib::mcp_servers::{McpRemoteForm, McpServers};
use corral_secrets::{McpSecrets, MemoryMcpSecrets};
use corral_tools::BoxFuture;
use corral_tools::mcp::{Connected, Connector, Hub, McpClient, RemoteConfig, ServerConfig};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, duplex};

const TOKEN: &str = "docs-token-Vb7nRq2Kx9Lw"; // gitleaks:allow (made-up test token)
const URL: &str = "https://mcp.example.com/mcp";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-mcp-remote-settings-{}-{}",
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

/// Fake remote servers offering `lookup`; records each start and the token item it was given.
#[derive(Default)]
struct Remotes {
    started: Mutex<Vec<(String, String, Option<String>)>>,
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
        self.started.lock().expect("started").push((
            remote.name.clone(),
            remote.url.clone(),
            remote.token.clone(),
        ));
        let name = remote.name.clone();
        Box::pin(async move {
            let (client_end, server_end) = duplex(1 << 16);
            let (r, w) = tokio::io::split(client_end);
            let (sr, mut sw) = tokio::io::split(server_end);
            tokio::spawn(async move {
                let mut lines = BufReader::new(sr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let message: Value = serde_json::from_str(&line).expect("json");
                    let Some(id) = message.get("id") else {
                        continue;
                    };
                    let result = match message["method"].as_str() {
                        Some("initialize") => json!({"protocolVersion": "2025-06-18",
                            "capabilities": {}, "serverInfo": {"name": "fake", "version": "1"}}),
                        Some("tools/list") => json!({"tools": [
                            {"name": "lookup", "description": "Look up a page.",
                             "inputSchema": {"type": "object"}}]}),
                        _ => json!({}),
                    };
                    let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
                    sw.write_all(format!("{reply}\n").as_bytes())
                        .await
                        .expect("write");
                }
            });
            let (client, _) = McpClient::connect(&name, r, w)
                .await
                .map_err(|e| e.to_string())?;
            let tools = client.tools().await.map_err(|e| e.to_string())?;
            Ok(Connected {
                client: Arc::new(client),
                tools,
                process: None,
            })
        })
    }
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

fn form() -> McpRemoteForm {
    McpRemoteForm {
        name: "docs".into(),
        url: URL.into(),
        token: Some(TOKEN.into()),
    }
}

fn list_text(w: &World) -> String {
    std::fs::read_to_string(w.scratch.0.join("mcp-servers").join("grok.toml")).unwrap_or_default()
}

fn kept(w: &World) -> Option<String> {
    w.secrets
        .get_mcp("grok.docs.token")
        .expect("read")
        .map(|secret| secret.expose().to_owned())
}

// ---- TP-MCP-56: adding a remote server ----------------------------------------------------

#[tokio::test]
async fn tp_mcp_56_adding_a_remote_server_keeps_its_token_and_starts_it() {
    let w = world();
    w.servers
        .add_remote(&grok(), &w.scratch.0, form())
        .await
        .expect("added");

    let list = w.servers.load_list(&grok()).expect("list");
    assert!(list.servers.is_empty());
    assert_eq!(list.remotes.len(), 1);
    assert_eq!(list.remotes[0].url, URL);
    assert_eq!(list.remotes[0].token.as_deref(), Some("grok.docs.token"));
    assert_eq!(kept(&w).as_deref(), Some(TOKEN));
    assert!(
        !list_text(&w).contains(TOKEN),
        "the list holds a reference only"
    );
    assert_eq!(
        *w.remotes.started.lock().expect("started"),
        [(
            "docs".to_owned(),
            URL.to_owned(),
            Some("grok.docs.token".to_owned())
        )]
    );

    let view = w.servers.view(
        &grok(),
        "Grok",
        &w.editor.policies().load(&grok()).expect("policy"),
    );
    assert!(view.servers.is_empty());
    assert_eq!(view.remotes.len(), 1);
    let docs = &view.remotes[0];
    assert_eq!(docs.name, "docs");
    assert_eq!(docs.url, URL);
    assert!(docs.has_token);
    assert!(docs.running);
    assert!(!docs.trusted);
    let tools: Vec<(&str, RuleChoice)> =
        docs.tools.iter().map(|t| (t.id.as_str(), t.rule)).collect();
    assert_eq!(tools, [("docs/lookup", RuleChoice::Ask)]);
    assert!(!serde_json::to_string(&view).expect("json").contains(TOKEN));
}

#[tokio::test]
async fn tp_mcp_56_a_remote_server_without_a_token_keeps_none() {
    let w = world();
    let mut no_token = form();
    no_token.token = None;
    w.servers
        .add_remote(&grok(), &w.scratch.0, no_token)
        .await
        .expect("added");
    let list = w.servers.load_list(&grok()).expect("list");
    assert_eq!(list.remotes[0].token, None);
    assert_eq!(kept(&w), None);

    let w = world();
    let mut blank = form();
    blank.token = Some("   ".into());
    w.servers
        .add_remote(&grok(), &w.scratch.0, blank)
        .await
        .expect("a blank token is no token");
    assert_eq!(
        w.servers.load_list(&grok()).expect("list").remotes[0].token,
        None
    );
    assert_eq!(kept(&w), None);
}

// ---- TP-MCP-57: a remote server that can't be added ---------------------------------------

#[tokio::test]
async fn tp_mcp_57_a_remote_server_that_can_t_be_added_changes_nothing() {
    let w = world();
    w.servers
        .add_remote(&grok(), &w.scratch.0, form())
        .await
        .expect("added");
    let before = list_text(&w);

    let mut taken = form();
    taken.token = Some("other-token-Hd82kQ".into()); // gitleaks:allow (made-up)
    let mut bad: Vec<(McpRemoteForm, &str)> = vec![(taken, "name taken")];
    for (url, why) in [
        ("http://mcp.example.com/mcp", "plain HTTP off this Mac"),
        ("ftp://mcp.example.com", "not HTTPS"),
        (
            "https://user:pass@mcp.example.com/mcp",
            "a password in the address",
        ),
        ("mcp.example.com", "no scheme"),
    ] {
        let mut f = form();
        f.name = "other".into();
        f.url = url.into();
        bad.push((f, why));
    }
    let mut bad_name = form();
    bad_name.name = "Not A Name".into();
    bad.push((bad_name, "bad name"));
    let mut spaced = form();
    spaced.name = "other".into();
    spaced.token = Some("two words".into());
    bad.push((spaced, "a token with a space"));

    for (f, why) in bad {
        let token = f.token.clone().unwrap_or_default();
        let refusal = w
            .servers
            .add_remote(&grok(), &w.scratch.0, f)
            .await
            .expect_err(why);
        assert!(
            token.is_empty() || !refusal.contains(&token),
            "{why}: {refusal}"
        );
        assert_eq!(list_text(&w), before, "{why}");
        assert!(
            w.secrets
                .get_mcp("grok.other.token")
                .expect("read")
                .is_none(),
            "{why}"
        );
    }
    assert_eq!(
        kept(&w).as_deref(),
        Some(TOKEN),
        "the first server's token stays"
    );
}

// ---- TP-MCP-58: removing a remote server --------------------------------------------------

#[tokio::test]
async fn tp_mcp_58_removing_a_remote_server_stops_it_and_deletes_its_token() {
    let w = world();
    w.servers
        .add_remote(&grok(), &w.scratch.0, form())
        .await
        .expect("added");
    let refusal = w
        .servers
        .approve(&grok(), &w.scratch.0, "docs")
        .await
        .expect_err("a remote server has no program to approve");
    assert!(refusal.contains("docs"), "{refusal}");

    w.servers
        .remove(&grok(), &w.scratch.0, "docs")
        .await
        .expect("removed");
    assert!(
        w.servers
            .load_list(&grok())
            .expect("list")
            .remotes
            .is_empty()
    );
    assert_eq!(kept(&w), None);
    let view = w.servers.view(
        &grok(),
        "Grok",
        &w.editor.policies().load(&grok()).expect("policy"),
    );
    assert!(view.remotes.is_empty());
}

#[test]
fn tp_mcp_58_a_remote_form_s_debug_never_shows_its_token() {
    assert!(!format!("{:?}", form()).contains(TOKEN));
}
