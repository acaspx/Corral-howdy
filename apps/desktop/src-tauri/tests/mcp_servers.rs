//! Each agent's MCP servers in the app (M5 item 6; TP-MCP-41..44). An agent's list is
//! `<app data>/mcp-servers/<agent>.toml`; no file means no servers. A list that can't be used
//! means no servers for that agent (fail closed), and the agent's tools say why. The hub starts
//! each agent's servers in its folder, and the agent's file tools gain their tools.

use corral_core::ids::AgentId;
use corral_desktop_lib::agent_tools::file_tools_with;
use corral_desktop_lib::mcp_servers::McpServers;
use corral_policy::{Policy, Profile};
use corral_tools::mcp::{Connected, Connector, Hub, McpClient, ServerConfig};
use corral_tools::{BoxFuture, CheckpointDesk, ToolGateway};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, duplex};

const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// A scratch folder, cleaned up on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-mcp-{}-{}",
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

/// Starts fake servers offering one tool, `search`, and records where each started.
#[derive(Default)]
struct Fakes {
    started: Mutex<Vec<(String, PathBuf)>>,
}

impl Connector for Fakes {
    fn start(
        &self,
        config: &ServerConfig,
        cwd: &Path,
    ) -> BoxFuture<'static, Result<Connected, String>> {
        self.started
            .lock()
            .expect("started")
            .push((config.name.clone(), cwd.to_path_buf()));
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
                            {"name": "search", "inputSchema": {"type": "object"}}]}),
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

fn servers(scratch: &Scratch) -> (McpServers, Arc<Fakes>) {
    let fakes = Arc::new(Fakes::default());
    let servers = McpServers::new(Hub::new(fakes.clone()), scratch.0.join("mcp-servers"));
    (servers, fakes)
}

fn write(scratch: &Scratch, agent: &str, text: &str) {
    let dir = scratch.0.join("mcp-servers");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join(format!("{agent}.toml")), text).expect("write");
}

fn notes() -> String {
    format!(
        "[[servers]]\nname = \"notes\"\nprogram = \"/usr/local/bin/notes-mcp\"\nsha256 = \"{HASH}\"\n"
    )
}

fn offered(servers: &McpServers, agent: &AgentId) -> (Vec<String>, Vec<String>) {
    let mut gateway = ToolGateway::new();
    let said = servers.offer(agent, &mut gateway, &Policy::new(Profile::default()));
    (
        gateway.offered().into_iter().map(|t| t.wire_name).collect(),
        said,
    )
}

#[test]
fn tp_mcp_41_an_agent_s_list_is_its_own_file_and_no_file_is_no_servers() {
    let scratch = Scratch::new();
    let (servers, _) = servers(&scratch);
    let grok = AgentId::from("grok");
    assert_eq!(
        servers.path(&grok).expect("path"),
        scratch.0.join("mcp-servers").join("grok.toml")
    );
    assert_eq!(servers.load(&grok).expect("no file"), Vec::new());
    write(&scratch, "grok", &notes());
    assert_eq!(servers.load(&grok).expect("loads")[0].name, "notes");
    assert!(
        servers.path(&AgentId::from("../grok")).is_err(),
        "an agent ID that isn't a plain file name has no list"
    );
}

#[test]
fn tp_mcp_41_a_list_that_can_t_be_used_says_why_without_its_secrets() {
    let scratch = Scratch::new();
    let (servers, _) = servers(&scratch);
    let grok = AgentId::from("grok");
    write(
        &scratch,
        "grok",
        &format!(
            "{}secrets = {{ NOTES_TOKEN = \"made-up-notes-token\" }}\n",
            notes()
        ), // gitleaks:allow
    );
    let why = servers.load(&grok).expect_err("a literal secret");
    assert!(why.contains("grok.toml"), "{why}");
    assert!(!why.contains("made-up-notes-token"), "{why}");
}

#[tokio::test]
async fn tp_mcp_42_starting_an_agent_runs_its_servers_in_its_folder() {
    let scratch = Scratch::new();
    let (servers, fakes) = servers(&scratch);
    let grok = AgentId::from("grok");
    write(&scratch, "grok", &notes());
    let folder = scratch.0.join("Grok");
    let before = servers.version(&grok);
    servers.start(&grok, &folder).await;
    assert!(
        servers.version(&grok) > before,
        "so Grok is built again with the tools"
    );
    assert_eq!(
        *fakes.started.lock().expect("started"),
        [("notes".to_owned(), folder)]
    );
    assert_eq!(offered(&servers, &grok).0, ["mcp_notes_search"]);
}

#[tokio::test]
async fn tp_mcp_43_a_list_that_can_t_be_used_gives_no_servers_and_says_why() {
    let scratch = Scratch::new();
    let (servers, fakes) = servers(&scratch);
    let grok = AgentId::from("grok");
    write(&scratch, "grok", &notes());
    servers.start(&grok, &scratch.0).await;
    write(&scratch, "grok", "[[servers]]\nname = \"No tes\"\n");
    servers.start(&grok, &scratch.0).await;
    let (tools, said) = offered(&servers, &grok);
    assert!(tools.is_empty(), "fail closed: the old servers stop too");
    assert!(said.iter().any(|s| s.contains("grok.toml")), "{said:?}");
    assert_eq!(fakes.started.lock().expect("started").len(), 1);
}

#[tokio::test]
async fn tp_mcp_44_an_agent_s_file_tools_gain_its_servers_tools() {
    let scratch = Scratch::new();
    let (servers, _) = servers(&scratch);
    let grok = AgentId::from("grok");
    write(&scratch, "grok", &notes());
    servers.start(&grok, &scratch.0).await;
    let (setup, said) = file_tools_with(
        &scratch.0.join("Grok"),
        Arc::new(CheckpointDesk::default()),
        Policy::new(Profile::default()),
        |gateway, policy| servers.offer(&grok, gateway, policy),
    )
    .expect("tools");
    assert!(said.is_empty(), "{said:?}");
    let names: Vec<String> = setup
        .gateway
        .offered()
        .into_iter()
        .map(|t| t.wire_name)
        .collect();
    assert_eq!(
        names,
        ["fs_delete", "fs_read", "fs_write", "mcp_notes_search"]
    );
}
