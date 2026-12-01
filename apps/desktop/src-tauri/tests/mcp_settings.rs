//! The MCP server settings (M5 item 6; security model T23, T29; TP-MCP-50..55). Adding a server
//! records its program's SHA-256 (adding it is the approval: a changed program won't start until
//! approved again), keeps each secret in its own Keychain item and only a reference in the list,
//! and starts the server. Removing one stops it and deletes its secrets. A tool's rule and a
//! server's trust are the agent's policy, saved like any rule. Nothing the settings show or save
//! ever holds a secret's value.

use corral_core::ids::AgentId;
use corral_desktop_lib::agent_policies::{PolicyEditor, RuleChoice};
use corral_desktop_lib::mcp_servers::{McpSecretEntry, McpServerForm, McpServers};
use corral_secrets::{McpSecrets, MemoryMcpSecrets};
use corral_tools::BoxFuture;
use corral_tools::mcp::{Connected, Connector, Hub, McpClient, ServerConfig, sha256_file};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, duplex};

const TOKEN: &str = "notes-token-Qm4sXv81Lp2"; // gitleaks:allow (made-up test token)

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-mcp-settings-{}-{}",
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

/// Fake servers offering `search` and `create_note`; records each start.
#[derive(Default)]
struct Fakes {
    started: Mutex<Vec<String>>,
}

impl Connector for Fakes {
    fn start(
        &self,
        config: &ServerConfig,
        _cwd: &Path,
    ) -> BoxFuture<'static, Result<Connected, String>> {
        self.started
            .lock()
            .expect("started")
            .push(config.name.clone());
        let name = config.name.clone();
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
                            {"name": "search", "description": "Search notes.",
                             "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}},
                            {"name": "create_note", "inputSchema": {"type": "object"}}]}),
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
    fakes: Arc<Fakes>,
}

fn world() -> World {
    let scratch = Scratch::new();
    let fakes = Arc::new(Fakes::default());
    let secrets = Arc::new(MemoryMcpSecrets::default());
    let servers = McpServers::new(Hub::new(fakes.clone()), scratch.0.join("mcp-servers"))
        .with_secrets(secrets.clone());
    let editor = PolicyEditor::open(scratch.0.join("policies"));
    World {
        scratch,
        servers,
        secrets,
        editor,
        fakes,
    }
}

fn grok() -> AgentId {
    AgentId::from("grok")
}

/// A program of our own, so a test can change it.
fn program(w: &World, text: &str) -> PathBuf {
    let path = w.scratch.0.join("notes-mcp");
    std::fs::write(&path, text).expect("program");
    path
}

fn form(program: &Path) -> McpServerForm {
    McpServerForm {
        name: "notes".into(),
        program: program.display().to_string(),
        args: vec!["--stdio".into()],
        secrets: vec![McpSecretEntry {
            var: "NOTES_TOKEN".into(),
            value: TOKEN.into(),
        }],
    }
}

fn list_text(w: &World) -> String {
    std::fs::read_to_string(w.scratch.0.join("mcp-servers").join("grok.toml")).unwrap_or_default()
}

// ---- TP-MCP-50: adding a server ----------------------------------------------------------

#[tokio::test]
async fn tp_mcp_50_adding_a_server_records_its_program_keeps_its_secret_and_starts_it() {
    let w = world();
    let program = program(&w, "#!/bin/sh\n");
    w.servers
        .add(&grok(), &w.scratch.0, form(&program))
        .await
        .expect("added");

    let saved = w.servers.load(&grok()).expect("list");
    assert_eq!(saved.len(), 1);
    assert_eq!(
        saved[0].sha256,
        sha256_file(&program).expect("hash"),
        "adding is the approval"
    );
    assert_eq!(saved[0].secrets["NOTES_TOKEN"], "grok.notes.notes_token");
    assert_eq!(
        w.secrets
            .get_mcp("grok.notes.notes_token")
            .expect("read")
            .expect("kept")
            .expose(),
        TOKEN
    );
    assert!(
        !list_text(&w).contains(TOKEN),
        "the list holds a reference only"
    );
    assert_eq!(*w.fakes.started.lock().expect("started"), ["notes"]);

    let view = w.servers.view(
        &grok(),
        "Grok",
        &w.editor.policies().load(&grok()).expect("policy"),
    );
    assert_eq!(view.servers.len(), 1);
    let notes = &view.servers[0];
    assert!(notes.running);
    assert_eq!(notes.secrets, ["NOTES_TOKEN"]);
    let tools: Vec<(&str, RuleChoice, Option<bool>)> = notes
        .tools
        .iter()
        .map(|t| (t.id.as_str(), t.rule, t.read_only_hint))
        .collect();
    assert_eq!(
        tools,
        [
            ("notes/search", RuleChoice::Ask, Some(true)),
            ("notes/create_note", RuleChoice::Ask, None)
        ]
    );
    assert!(!notes.trusted);
    assert!(!serde_json::to_string(&view).expect("json").contains(TOKEN));
}

#[tokio::test]
async fn tp_mcp_51_a_server_that_can_t_be_added_changes_nothing() {
    let w = world();
    let program = program(&w, "#!/bin/sh\n");
    let mut taken = form(&program);
    w.servers
        .add(&grok(), &w.scratch.0, taken.clone())
        .await
        .expect("first");
    taken.secrets[0].value = "another-made-up-token".into(); // gitleaks:allow
    let before = list_text(&w);
    let mut cases = vec![(taken, "a name taken")];
    let mut relative = form(&program);
    relative.name = "other".into();
    relative.program = "notes-mcp".into();
    cases.push((relative, "a relative program"));
    let mut missing = form(&program);
    missing.name = "other".into();
    missing.program = w.scratch.0.join("nope").display().to_string();
    cases.push((missing, "a program that isn't there"));
    let mut lower = form(&program);
    lower.name = "other".into();
    lower.secrets[0].var = "token".into();
    cases.push((lower, "a variable that isn't UPPER_CASE"));
    let mut spaced = form(&program);
    spaced.name = "other".into();
    spaced.secrets[0].value = "two words".into();
    cases.push((spaced, "a value with a space"));
    for (form, why) in cases {
        let refused = w
            .servers
            .add(&grok(), &w.scratch.0, form)
            .await
            .expect_err(why);
        assert!(
            !refused.contains(TOKEN) && !refused.contains("two words"),
            "{why}: {refused}"
        );
        assert_eq!(list_text(&w), before, "{why}");
    }
    assert!(
        w.secrets
            .get_mcp("grok.other.notes_token")
            .expect("read")
            .is_none()
    );
    assert_eq!(
        w.secrets
            .get_mcp("grok.notes.notes_token")
            .expect("read")
            .expect("kept")
            .expose(),
        TOKEN,
        "the first server's secret is untouched"
    );
}

// ---- TP-MCP-52: removing one -------------------------------------------------------------

#[tokio::test]
async fn tp_mcp_52_removing_a_server_stops_it_and_deletes_its_secrets() {
    let w = world();
    let program = program(&w, "#!/bin/sh\n");
    w.servers
        .add(&grok(), &w.scratch.0, form(&program))
        .await
        .expect("added");
    w.servers
        .remove(&grok(), &w.scratch.0, "notes")
        .await
        .expect("removed");
    assert_eq!(w.servers.load(&grok()).expect("list"), Vec::new());
    assert!(
        w.secrets
            .get_mcp("grok.notes.notes_token")
            .expect("read")
            .is_none()
    );
    let view = w.servers.view(
        &grok(),
        "Grok",
        &w.editor.policies().load(&grok()).expect("policy"),
    );
    assert!(view.servers.is_empty());
    assert!(
        w.servers
            .remove(&grok(), &w.scratch.0, "notes")
            .await
            .is_err(),
        "not there"
    );
}

// ---- TP-MCP-53: approving a changed program ----------------------------------------------

#[tokio::test]
async fn tp_mcp_53_approving_records_the_program_as_it_is_now() {
    let w = world();
    let program = program(&w, "#!/bin/sh\n");
    w.servers
        .add(&grok(), &w.scratch.0, form(&program))
        .await
        .expect("added");
    std::fs::write(&program, "#!/bin/sh\necho changed\n").expect("change");
    let now = sha256_file(&program).expect("hash");
    assert_ne!(w.servers.load(&grok()).expect("list")[0].sha256, now);
    w.servers
        .approve(&grok(), &w.scratch.0, "notes")
        .await
        .expect("approved");
    assert_eq!(w.servers.load(&grok()).expect("list")[0].sha256, now);
    assert_eq!(
        w.fakes.started.lock().expect("started").len(),
        2,
        "started again"
    );
}

// ---- TP-MCP-54: a tool's rule and a server's trust ---------------------------------------

#[tokio::test]
async fn tp_mcp_54_a_tool_s_rule_and_a_server_s_trust_are_saved_in_the_agent_s_policy() {
    let w = world();
    let program = program(&w, "#!/bin/sh\n");
    w.servers
        .add(&grok(), &w.scratch.0, form(&program))
        .await
        .expect("added");
    let before = w.editor.version(&grok());
    w.editor
        .set_mcp_rule("grok", "notes/search", Some(RuleChoice::Allow))
        .expect("set");
    w.editor
        .set_mcp_trusted("grok", "notes", true)
        .expect("trusted");
    assert!(
        w.editor.version(&grok()) >= before + 2,
        "Grok is built again under it"
    );
    let policy = w.editor.policies().load(&grok()).expect("saved");
    assert!(!policy.mcp_taints("notes"));
    let view = w.servers.view(&grok(), "Grok", &policy);
    let notes = &view.servers[0];
    assert!(notes.trusted);
    let search = notes
        .tools
        .iter()
        .find(|t| t.id == "notes/search")
        .expect("search");
    assert_eq!(
        (search.own, search.rule),
        (Some(RuleChoice::Allow), RuleChoice::Allow)
    );
    w.editor
        .set_mcp_rule("grok", "notes/search", None)
        .expect("cleared");
    assert_eq!(
        w.editor
            .policies()
            .load(&grok())
            .expect("saved")
            .mcp_rule("notes/search"),
        None
    );
    assert!(
        w.editor
            .set_mcp_rule("grok", "search", Some(RuleChoice::Allow))
            .is_err()
    );
    assert!(
        w.editor
            .set_mcp_rule("nobody", "notes/search", Some(RuleChoice::Allow))
            .is_err()
    );
}

// ---- TP-MCP-55: a list that can't be used ------------------------------------------------

#[tokio::test]
async fn tp_mcp_55_a_list_that_can_t_be_used_is_shown_and_not_added_to() {
    let w = world();
    let dir = w.scratch.0.join("mcp-servers");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("grok.toml"), "[[servers]]\nname = \"No tes\"\n").expect("write");
    let view = w.servers.view(
        &grok(),
        "Grok",
        &w.editor.policies().load(&grok()).expect("policy"),
    );
    assert!(
        view.problem
            .as_deref()
            .is_some_and(|p| p.contains("grok.toml")),
        "{view:?}"
    );
    let program = program(&w, "#!/bin/sh\n");
    assert!(
        w.servers
            .add(&grok(), &w.scratch.0, form(&program))
            .await
            .is_err()
    );
    assert!(
        w.secrets
            .get_mcp("grok.notes.notes_token")
            .expect("read")
            .is_none()
    );
}

// ---- TP-MCP-78: remote servers survive the settings ---------------------------------------

#[tokio::test]
async fn tp_mcp_78_adding_or_removing_a_local_server_keeps_the_remote_ones() {
    let w = world();
    let dir = w.scratch.0.join("mcp-servers");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("grok.toml"),
        "[[remotes]]\nname = \"docs\"\nurl = \"https://mcp.example.com/mcp\"\ntoken = \"keychain:grok.docs.token\"\n",
    )
    .expect("list");
    let program = program(&w, "#!/bin/sh\n");

    w.servers
        .add(&grok(), &w.scratch.0, form(&program))
        .await
        .expect("add");
    let list = w.servers.load_list(&grok()).expect("list");
    assert_eq!(list.servers.len(), 1);
    assert_eq!(list.remotes.len(), 1, "{}", list_text(&w));
    assert_eq!(list.remotes[0].url, "https://mcp.example.com/mcp");
    assert_eq!(list.remotes[0].token.as_deref(), Some("grok.docs.token"));

    w.servers
        .remove(&grok(), &w.scratch.0, "notes")
        .await
        .expect("remove");
    let list = w.servers.load_list(&grok()).expect("list");
    assert!(list.servers.is_empty());
    assert_eq!(list.remotes.len(), 1, "{}", list_text(&w));

    // A remote server's name is taken for a local one too.
    let mut taken = form(&program);
    taken.name = "docs".into();
    let why = w
        .servers
        .add(&grok(), &w.scratch.0, taken)
        .await
        .expect_err("name taken");
    assert!(why.contains("docs"), "{why}");
    assert_eq!(w.servers.load_list(&grok()).expect("list").remotes.len(), 1);
}
