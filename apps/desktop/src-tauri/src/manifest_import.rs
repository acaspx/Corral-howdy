//! The main window's imported agents (M5 item 5; TP-MAN-08..10): its commands.
//!
//! Choosing a manifest opens the macOS Open panel from here, in Rust. The window is granted none
//! of the dialog plugin's commands, so it never names a path: it gets the preview of the file the
//! user picked, and imports by that preview's ticket. Importing or removing an agent brings the
//! corral in line (its drop, its caps, its MCP servers).

use crate::agent_manifests::{AgentManifests, CustomAgentView, ManifestPreview};
use crate::agent_names::AgentNames;
use crate::agent_tools::agent_folder;
use crate::chatgpt_signin::ChatGptSignIn;
use crate::claude_code::ClaudeCodeSetup;
use crate::custom_agents::taken_names;
use crate::keys::{Keys, connected, corral_follows_keys};
use crate::mcp_servers::McpServers;
use corral_adapters::catalog::CliAgent;
use corral_core::ids::AgentId;
use corral_tools::mcp::McpList;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

/// The CLI agents the user added.
fn added_cli(claude_code: &ClaudeCodeSetup) -> Vec<CliAgent> {
    if claude_code.added().is_some() {
        vec![CliAgent::ClaudeCode]
    } else {
        Vec::new()
    }
}

/// The imported agents as the window shows them.
fn views(
    manifests: &AgentManifests,
    keys: &Keys,
    sign_in: &ChatGptSignIn,
) -> Result<Vec<CustomAgentView>, String> {
    manifests.views(&connected(keys.0.as_ref(), sign_in.plan()))
}

/// Command: the imported agents, read-only (TP-MAN-08).
#[tauri::command(async)]
pub fn custom_agents(
    manifests: State<'_, Arc<AgentManifests>>,
    keys: State<'_, Keys>,
    sign_in: State<'_, Arc<ChatGptSignIn>>,
) -> Result<Vec<CustomAgentView>, String> {
    views(&manifests, &keys, &sign_in)
}

/// Command: opens the Open panel for a manifest and previews the one picked: what importing it
/// would add, and a ticket to import it by. `None` when the user cancels. Adds nothing.
#[tauri::command]
pub async fn choose_agent_manifest(
    app: AppHandle,
    manifests: State<'_, Arc<AgentManifests>>,
    names: State<'_, AgentNames>,
    claude_code: State<'_, Arc<ClaudeCodeSetup>>,
) -> Result<Option<ManifestPreview>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut panel = app
        .dialog()
        .file()
        .set_title("Choose an agent manifest")
        .add_filter("Corral agent manifest", &["toml"]);
    if let Some(window) = app.get_webview_window("main") {
        panel = panel.set_parent(&window);
    }
    panel.pick_file(move |file| {
        // The receiver only goes away if the command was dropped; then nobody's waiting.
        let _ = tx.send(file);
    });
    let picked = rx
        .await
        .map_err(|_| "The Open panel closed without an answer.".to_owned())?;
    let Some(file) = picked else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|e| format!("That file can't be opened from here: {e}"))?;
    let taken = taken_names(&names, &added_cli(&claude_code));
    manifests.preview(&path, &taken).map(Some)
}

/// Command: imports the preview `ticket` showed, starts the agent's pinned MCP servers in its
/// folder, and brings the corral in line. Returns the imported agents.
#[tauri::command]
pub async fn import_agent_manifest(
    app: AppHandle,
    manifests: State<'_, Arc<AgentManifests>>,
    servers: State<'_, Arc<McpServers>>,
    keys: State<'_, Keys>,
    sign_in: State<'_, Arc<ChatGptSignIn>>,
    ticket: String,
) -> Result<Vec<CustomAgentView>, String> {
    let imported = manifests.import(&ticket)?;
    match app.path().home_dir() {
        Ok(home) => {
            let folder = agent_folder(&home, imported.manifest.name.as_str());
            let id = AgentId::from(imported.agent.as_str());
            servers
                .start_list(&id, &folder, manifests.servers(&imported))
                .await;
        }
        Err(e) => eprintln!(
            "corral: no home folder, so {}'s MCP servers didn't start: {e}",
            imported.manifest.name
        ),
    }
    corral_follows_keys(&app, keys.0.as_ref());
    views(&manifests, &keys, &sign_in)
}

/// Command: removes the imported agent `agent`: stops its MCP servers, removes its manifest,
/// pinned servers and icon (its folder under `~/Corral` and what's in it stay), and brings the
/// corral in line. Returns the imported agents left.
#[tauri::command]
pub async fn remove_custom_agent(
    app: AppHandle,
    manifests: State<'_, Arc<AgentManifests>>,
    servers: State<'_, Arc<McpServers>>,
    keys: State<'_, Keys>,
    sign_in: State<'_, Arc<ChatGptSignIn>>,
    agent: String,
) -> Result<Vec<CustomAgentView>, String> {
    let imported = manifests
        .get(&agent)?
        .ok_or_else(|| format!("There's no imported agent {agent:?}."))?;
    manifests.remove(&imported.agent)?;
    // An empty list stops its servers; the folder they ran in is no longer used.
    servers
        .start_list(
            &AgentId::from(imported.agent.as_str()),
            &imported.folder,
            Ok(McpList::default()),
        )
        .await;
    corral_follows_keys(&app, keys.0.as_ref());
    views(&manifests, &keys, &sign_in)
}
