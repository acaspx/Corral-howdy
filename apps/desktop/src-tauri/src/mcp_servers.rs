//! Each agent's MCP servers in the app (M5 item 6; TP-MCP-41..44): wiring only. What a server's
//! tools may do is the policy's decision (`mcp.call`, a rule per tool), and how a server is
//! started, checked and spoken to is `corral_tools::mcp`'s.
//!
//! - **Where:** an agent's list is `<app data>/mcp-servers/<agent>.toml`
//!   (`corral_tools::mcp::servers_from_toml`). No file means no servers.
//! - **Fail closed:** a list that can't be used gives that agent no servers (the ones it had stop)
//!   and its tools say why, never quoting the file's secrets.
//! - **Running:** the hub starts an agent's servers in its folder, its secrets read from the
//!   Keychain at launch, and moves the agent's version on, so it's built again with their tools.

use crate::agent_names::AgentNames;
use crate::agent_policies::{PolicyEditor, RuleChoice};
use corral_adapters::catalog::agent_for;
use corral_core::corral_view::AgentCard;
use corral_core::domain::ActionClass;
use corral_core::ids::AgentId;
use corral_policy::{Policy, Profile};
use corral_secrets::{McpSecrets, MemoryMcpSecrets, Provider, Secret};
use corral_tools::ToolGateway;
use corral_tools::mcp::{Hub, McpList, ServerConfig, list_from_toml, list_to_toml, sha256_file};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

/// The agents that can have MCP servers: the providers' agents, whose tools run through the
/// gateway. CLI agents run their own tools (S4).
pub const MCP_PROVIDERS: [Provider; 3] = [Provider::Xai, Provider::Anthropic, Provider::OpenAi];

/// Every agent's MCP servers: their lists on disk, their secrets, and the hub that runs them.
pub struct McpServers {
    hub: Arc<Hub>,
    dir: PathBuf,
    secrets: Arc<dyn McpSecrets>,
    /// Why an agent's list couldn't be used, until it can.
    problems: Mutex<HashMap<AgentId, String>>,
    /// One change to the lists at a time.
    editing: tokio::sync::Mutex<()>,
}

impl McpServers {
    /// The lists in `dir`, run by `hub`, with secrets in memory until [`McpServers::with_secrets`].
    pub fn new(hub: Arc<Hub>, dir: PathBuf) -> Self {
        Self {
            hub,
            dir,
            secrets: Arc::new(MemoryMcpSecrets::default()),
            problems: Mutex::new(HashMap::new()),
            editing: tokio::sync::Mutex::new(()),
        }
    }

    /// The same, keeping secrets in `secrets` (the Keychain in the app).
    pub fn with_secrets(self, secrets: Arc<dyn McpSecrets>) -> Self {
        Self { secrets, ..self }
    }

    /// The hub, to stop every server when the app quits.
    pub fn hub(&self) -> &Arc<Hub> {
        &self.hub
    }

    /// Where `agent`'s list is saved. An ID that isn't a plain file name has none.
    pub fn path(&self, agent: &AgentId) -> Result<PathBuf, String> {
        let id = agent.as_str();
        let plain = !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if !plain {
            return Err(format!("{id:?} can't have an MCP server list"));
        }
        Ok(self.dir.join(format!("{id}.toml")))
    }

    /// `agent`'s servers on this Mac as saved: none without a file, or why the file can't be
    /// used.
    pub fn load(&self, agent: &AgentId) -> Result<Vec<ServerConfig>, String> {
        self.load_list(agent).map(|list| list.servers)
    }

    /// `agent`'s whole list as saved, remote servers included: empty without a file, or why the
    /// file can't be used.
    pub fn load_list(&self, agent: &AgentId) -> Result<McpList, String> {
        let path = self.path(agent)?;
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(McpList::default()),
            Err(e) => return Err(format!("couldn't read {}: {e}", path.display())),
        };
        list_from_toml(&text).map_err(|e| format!("{} can't be used: {e}", path.display()))
    }

    /// Starts `agent`'s servers in `cwd` as its list says now: a list that can't be used gives
    /// it none, and says why from then on.
    pub async fn start(&self, agent: &AgentId, cwd: &Path) {
        let list = match self.load_list(agent) {
            Ok(list) => {
                self.set_problem(agent, None);
                list
            }
            Err(why) => {
                eprintln!("corral: {why}; {agent} has no MCP servers");
                self.set_problem(agent, Some(why));
                McpList::default()
            }
        };
        self.hub.set_list(agent, cwd, list).await;
    }

    /// Puts `agent`'s servers' tools on `gateway` under `policy`. Returns what's missing and why.
    pub fn offer(
        &self,
        agent: &AgentId,
        gateway: &mut ToolGateway,
        policy: &Policy,
    ) -> Vec<String> {
        let mut said = Vec::new();
        match self.problems.lock() {
            Ok(problems) => said.extend(problems.get(agent).cloned()),
            Err(_) => said.push("the MCP server lists' state is poisoned".into()),
        }
        said.extend(self.hub.offer(agent, gateway, policy));
        said
    }

    /// A number that moves on whenever `agent`'s servers change.
    pub fn version(&self, agent: &AgentId) -> u64 {
        self.hub.version(agent)
    }

    // ---- The settings (TP-MCP-50..55) ----------------------------------------------------

    /// Adds `form`'s server to `agent`'s list and starts the list in `cwd`. Adding records the
    /// program's SHA-256: it's the user's approval of that program (T23). Each secret goes to its
    /// own Keychain item, `<agent>.<server>.<variable>`, and the list keeps only a reference
    /// (T29). A server that can't be added changes nothing, and the refusal never holds a secret.
    pub async fn add(
        &self,
        agent: &AgentId,
        cwd: &Path,
        form: McpServerForm,
    ) -> Result<(), String> {
        let _one = self.editing.lock().await;
        let mut list = self
            .load_list(agent)
            .map_err(|why| format!("{why}. Fix or remove that file before adding a server."))?;
        let taken = list.servers.iter().any(|server| server.name == form.name)
            || list.remotes.iter().any(|remote| remote.name == form.name);
        if taken {
            return Err(format!("There's already a server called {:?}.", form.name));
        }
        let program = PathBuf::from(&form.program);
        if !program.is_absolute() {
            return Err("Choose the server's program by its full path.".into());
        }
        let sha256 = sha256_file(&program)
            .map_err(|e| format!("Couldn't read {}: {e}", program.display()))?;
        let mut references = BTreeMap::new();
        let mut values = Vec::with_capacity(form.secrets.len());
        for entry in form.secrets {
            let item = format!("{agent}.{}.{}", form.name, entry.var.to_ascii_lowercase());
            let secret = Secret::token(entry.value).map_err(|e| format!("{}: {e}", entry.var))?;
            references.insert(entry.var, item.clone());
            values.push((item, secret));
        }
        list.servers.push(ServerConfig {
            name: form.name,
            program,
            sha256,
            args: form.args,
            secrets: references,
        });
        // The list as it will be read back: every check, before anything is kept.
        let text = checked_text(&list)?;
        for (kept, (item, secret)) in values.iter().enumerate() {
            if let Err(e) = self.secrets.set_mcp(item, secret) {
                self.forget(values.iter().take(kept).map(|(item, _)| item.as_str()));
                return Err(format!("Couldn't keep the secret in the Keychain: {e}"));
            }
        }
        if let Err(why) = self.save(agent, &text) {
            self.forget(values.iter().map(|(item, _)| item.as_str()));
            return Err(why);
        }
        self.start(agent, cwd).await;
        Ok(())
    }

    /// Removes `name` from `agent`'s list, stops it and deletes its secrets.
    pub async fn remove(&self, agent: &AgentId, cwd: &Path, name: &str) -> Result<(), String> {
        let _one = self.editing.lock().await;
        let mut list = self.load_list(agent)?;
        let at = list
            .servers
            .iter()
            .position(|server| server.name == name)
            .ok_or_else(|| format!("There's no server called {name:?}."))?;
        let removed = list.servers.remove(at);
        self.save(agent, &checked_text(&list)?)?;
        self.forget(removed.secrets.values().map(String::as_str));
        self.start(agent, cwd).await;
        Ok(())
    }

    /// Records `name`'s program as it is now, the user's approval of a changed program (T23),
    /// and starts the list again.
    pub async fn approve(&self, agent: &AgentId, cwd: &Path, name: &str) -> Result<(), String> {
        let _one = self.editing.lock().await;
        let mut list = self.load_list(agent)?;
        let server = list
            .servers
            .iter_mut()
            .find(|server| server.name == name)
            .ok_or_else(|| format!("There's no server called {name:?}."))?;
        server.sha256 = sha256_file(&server.program)
            .map_err(|e| format!("Couldn't read {}: {e}", server.program.display()))?;
        self.save(agent, &checked_text(&list)?)?;
        self.start(agent, cwd).await;
        Ok(())
    }

    /// `agent`'s servers as the settings show them, under `policy`: never a secret's value.
    pub fn view(&self, agent: &AgentId, agent_name: &str, policy: &Policy) -> McpAgentView {
        let list = match self.load(agent) {
            Ok(list) => list,
            Err(why) => {
                return McpAgentView {
                    agent: agent.as_str().to_owned(),
                    agent_name: agent_name.to_owned(),
                    servers: Vec::new(),
                    problem: Some(why),
                };
            }
        };
        let status = self.hub.status(agent);
        let servers = list
            .into_iter()
            .map(|config| {
                let found = status.iter().find(|s| s.name == config.name);
                McpServerView {
                    trusted: !policy.mcp_taints(&config.name),
                    running: found.is_some_and(|s| s.problem.is_none()),
                    problem: found.and_then(|s| s.problem.clone()),
                    tools: found
                        .map(|s| {
                            s.tools
                                .iter()
                                .map(|tool| McpToolView {
                                    id: tool.id.clone(),
                                    name: tool.title.clone().unwrap_or_else(|| tool.name.clone()),
                                    description: tool.description.clone(),
                                    read_only_hint: tool.read_only_hint,
                                    own: policy.mcp_rule(&tool.id).map(RuleChoice::from),
                                    rule: policy.mcp_effective(&tool.id).into(),
                                    default: policy.effective(ActionClass::McpCall).rule.into(),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    secrets: config.secrets.keys().cloned().collect(),
                    program: config.program.display().to_string(),
                    args: config.args,
                    name: config.name,
                }
            })
            .collect();
        McpAgentView {
            agent: agent.as_str().to_owned(),
            agent_name: agent_name.to_owned(),
            servers,
            problem: None,
        }
    }

    /// Saves `agent`'s list: a temporary file, then a rename.
    fn save(&self, agent: &AgentId, text: &str) -> Result<(), String> {
        let path = self.path(agent)?;
        let fail = |why: String| format!("Couldn't save {agent}'s MCP servers: {why}");
        std::fs::create_dir_all(&self.dir).map_err(|e| fail(e.to_string()))?;
        let mut temp = path.clone().into_os_string();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        std::fs::write(&temp, text.as_bytes()).map_err(|e| fail(e.to_string()))?;
        if let Err(e) = std::fs::rename(&temp, &path) {
            if let Err(cleanup) = std::fs::remove_file(&temp) {
                eprintln!("corral: couldn't remove {}: {cleanup}", temp.display());
            }
            return Err(fail(e.to_string()));
        }
        Ok(())
    }

    /// Deletes these Keychain items, saying which couldn't be.
    fn forget<'a>(&self, items: impl Iterator<Item = &'a str>) {
        for item in items {
            if let Err(e) = self.secrets.delete_mcp(item) {
                eprintln!("corral: couldn't delete the Keychain item for {item}: {e}");
            }
        }
    }

    fn set_problem(&self, agent: &AgentId, problem: Option<String>) {
        match self.problems.lock() {
            Ok(mut problems) => match problem {
                Some(problem) => {
                    problems.insert(agent.clone(), problem);
                }
                None => {
                    problems.remove(agent);
                }
            },
            Err(_) => eprintln!("corral: the MCP server lists' state is poisoned"),
        }
    }
}

/// `list` as TOML, once it reads back as the same list: every check the file gets on load.
fn checked_text(list: &McpList) -> Result<String, String> {
    let text = list_to_toml(list).map_err(|e| sentence(&e.to_string()))?;
    list_from_toml(&text).map_err(|e| sentence(&e.to_string()))?;
    Ok(text)
}

/// An error starting with a capital letter.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

// ---- What the window sees and sends -------------------------------------------------------

/// One tool of a running server, as the settings show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct McpToolView {
    /// `<server>/<tool>`: the name its rule is saved under.
    pub id: String,
    /// Its title, or its name on the server.
    pub name: String,
    /// What the server says it does. Untrusted, cleaned.
    pub description: String,
    /// The server's `readOnlyHint`: a hint only, it decides nothing.
    pub read_only_hint: Option<bool>,
    /// The agent's own rule for it, if it has one.
    pub own: Option<RuleChoice>,
    /// What the policy does with a call to it.
    pub rule: RuleChoice,
    /// What it would do without the tool's own rule: the agent's `mcp.call` rule.
    pub default: RuleChoice,
}

/// One of an agent's servers, as the settings show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct McpServerView {
    /// Its name.
    pub name: String,
    /// Its program, by full path.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// The variables its secrets go in. Never their values.
    pub secrets: Vec<String>,
    /// Whether its output is trusted (it doesn't taint the run).
    pub trusted: bool,
    /// Whether it's running.
    pub running: bool,
    /// Why it didn't start, if it didn't (a changed program says so).
    pub problem: Option<String>,
    /// Its tools while it runs.
    pub tools: Vec<McpToolView>,
}

/// One agent's servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct McpAgentView {
    /// The agent's ID.
    pub agent: String,
    /// Its name.
    pub agent_name: String,
    /// Its servers, in the list's order.
    pub servers: Vec<McpServerView>,
    /// Why its list can't be used, if it can't.
    pub problem: Option<String>,
}

/// One secret for a server being added: its variable and value. The value goes to the Keychain
/// and nowhere else.
#[derive(Clone, PartialEq, Eq, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpSecretEntry {
    /// The variable, `UPPER_CASE`.
    pub var: String,
    /// The secret.
    pub value: String,
}

impl std::fmt::Debug for McpSecretEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpSecretEntry")
            .field("var", &self.var)
            .finish_non_exhaustive()
    }
}

/// A server to add.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpServerForm {
    /// Its name: 1 to 64 of a-z, 0-9, - and _.
    pub name: String,
    /// Its program, by full path.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Its secrets.
    pub secrets: Vec<McpSecretEntry>,
}

// ---- Commands -----------------------------------------------------------------------------

/// The agent `agent` names, if it's one that can have MCP servers.
fn card(app: &AppHandle, agent: &str) -> Result<AgentCard, String> {
    let names = app.state::<AgentNames>();
    MCP_PROVIDERS
        .into_iter()
        .map(|provider| names.card(provider))
        .find(|card| card.id.as_str() == agent)
        .ok_or_else(|| format!("{agent:?} can't have MCP servers"))
}

/// Where `card`'s agent works, which its servers run in.
fn folder(app: &AppHandle, card: &AgentCard) -> Result<PathBuf, String> {
    let home = app
        .path()
        .home_dir()
        .map_err(|e| format!("No home folder: {e}"))?;
    Ok(app.state::<AgentNames>().folder(&home, &card.id))
}

fn servers(app: &AppHandle) -> Arc<McpServers> {
    Arc::clone(app.state::<Arc<McpServers>>().inner())
}

/// Every agent's servers, under its policy (the defaults where its policy can't be used: the
/// policy editor says why).
fn views(app: &AppHandle) -> Vec<McpAgentView> {
    let editor = app.state::<PolicyEditor>();
    let servers = servers(app);
    let names = app.state::<AgentNames>();
    MCP_PROVIDERS
        .into_iter()
        .map(|provider| {
            let card = names.card(provider);
            let policy = editor
                .policies()
                .load(&card.id)
                .unwrap_or_else(|_| Policy::new(Profile::default()));
            servers.view(&card.id, &card.name, &policy)
        })
        .collect()
}

/// Every agent's MCP servers, for the main window.
#[tauri::command]
pub fn mcp_servers(app: AppHandle) -> Vec<McpAgentView> {
    views(&app)
}

/// Adds a server to an agent and starts it.
#[tauri::command]
pub async fn add_mcp_server(
    app: AppHandle,
    agent: String,
    server: McpServerForm,
) -> Result<Vec<McpAgentView>, String> {
    let card = card(&app, &agent)?;
    let cwd = folder(&app, &card)?;
    servers(&app).add(&card.id, &cwd, server).await?;
    Ok(views(&app))
}

/// Removes an agent's server, stops it and deletes its secrets.
#[tauri::command]
pub async fn remove_mcp_server(
    app: AppHandle,
    agent: String,
    name: String,
) -> Result<Vec<McpAgentView>, String> {
    let card = card(&app, &agent)?;
    let cwd = folder(&app, &card)?;
    servers(&app).remove(&card.id, &cwd, &name).await?;
    Ok(views(&app))
}

/// Approves a server's program as it is now, and starts it again.
#[tauri::command]
pub async fn approve_mcp_server(
    app: AppHandle,
    agent: String,
    name: String,
) -> Result<Vec<McpAgentView>, String> {
    let card = card(&app, &agent)?;
    let cwd = folder(&app, &card)?;
    servers(&app).approve(&card.id, &cwd, &name).await?;
    Ok(views(&app))
}

/// Sets or clears one MCP tool's rule in an agent's policy.
#[tauri::command]
pub fn set_mcp_tool_rule(
    app: AppHandle,
    agent: String,
    tool: String,
    rule: Option<RuleChoice>,
) -> Result<Vec<McpAgentView>, String> {
    app.state::<PolicyEditor>()
        .set_mcp_rule(&agent, &tool, rule)?;
    Ok(views(&app))
}

/// Trusts an agent's MCP server's output, or stops trusting it.
#[tauri::command]
pub fn set_mcp_trusted(
    app: AppHandle,
    agent: String,
    server: String,
    trusted: bool,
) -> Result<Vec<McpAgentView>, String> {
    app.state::<PolicyEditor>()
        .set_mcp_trusted(&agent, &server, trusted)?;
    Ok(views(&app))
}

/// The agents that can have servers, by ID, so the app starts theirs.
pub fn mcp_agents() -> Vec<AgentId> {
    MCP_PROVIDERS
        .into_iter()
        .map(|provider| agent_for(provider).id)
        .collect()
}
