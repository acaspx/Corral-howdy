//! Each agent's MCP servers in the app (M5 item 6; TP-MCP-41..44): wiring only. What a server's
//! tools may do is the policy's decision (`mcp.call`, a rule per tool), and how a server is
//! started, checked and spoken to is `corral_tools::mcp`'s.
//!
//! - **Where:** an agent's list is `<app data>/mcp-servers/<agent>.toml`
//!   (`corral_tools::mcp::list_from_toml`): servers on this Mac and remote ones. No file means no
//!   servers.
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
use corral_tools::mcp::oauth::{self, Fetch, SignIn};
use corral_tools::mcp::{
    Hub, McpList, RemoteConfig, ServerConfig, ServerStatus, SignIns, list_from_toml, list_to_toml,
    sha256_file,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

/// The agents that can have MCP servers: the providers' agents, whose tools run through the
/// gateway. CLI agents run their own tools (S4).
pub const MCP_PROVIDERS: [Provider; 4] = [
    Provider::Xai,
    Provider::Anthropic,
    Provider::OpenAi,
    Provider::Meta,
];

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
        self.start_list(agent, cwd, self.load_list(agent)).await;
    }

    /// Starts `list` as `agent`'s servers in `cwd`: an imported agent's, pinned at its import
    /// (TP-CUS-07). A list that can't be used gives it none, and says why from then on.
    pub async fn start_list(&self, agent: &AgentId, cwd: &Path, list: Result<McpList, String>) {
        let list = match list {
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

    /// Adds `form`'s remote server to `agent`'s list and starts the list in `cwd` (TP-MCP-56,
    /// 57). Its address is checked as the list's is on load: HTTPS, or plain HTTP only to this
    /// Mac. Its token, if it has one, goes to its own Keychain item, `<agent>.<server>.token`,
    /// and the list keeps only a reference (T29). A blank token is none. A server that can't be
    /// added changes nothing, and the refusal never holds the token.
    pub async fn add_remote(
        &self,
        agent: &AgentId,
        cwd: &Path,
        form: McpRemoteForm,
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
        let token = match form.token.filter(|token| !token.trim().is_empty()) {
            None => None,
            Some(token) => {
                let item = format!("{agent}.{}.token", form.name);
                let secret = Secret::token(token).map_err(|e| format!("The token: {e}"))?;
                Some((item, secret))
            }
        };
        list.remotes.push(RemoteConfig {
            name: form.name,
            url: form.url,
            token: token.as_ref().map(|(item, _)| item.clone()),
            sign_in: None,
        });
        // The list as it will be read back: every check, before anything is kept.
        let text = checked_text(&list)?;
        if let Some((item, secret)) = &token {
            self.secrets
                .set_mcp(item, secret)
                .map_err(|e| format!("Couldn't keep the token in the Keychain: {e}"))?;
        }
        if let Err(why) = self.save(agent, &text) {
            self.forget(token.iter().map(|(item, _)| item.as_str()));
            return Err(why);
        }
        self.start(agent, cwd).await;
        Ok(())
    }

    /// Removes `name` from `agent`'s list, on this Mac or remote, stops it and deletes its
    /// secrets.
    pub async fn remove(&self, agent: &AgentId, cwd: &Path, name: &str) -> Result<(), String> {
        let _one = self.editing.lock().await;
        let mut list = self.load_list(agent)?;
        let secrets: Vec<String> =
            if let Some(at) = list.servers.iter().position(|server| server.name == name) {
                list.servers.remove(at).secrets.into_values().collect()
            } else if let Some(at) = list.remotes.iter().position(|remote| remote.name == name) {
                let removed = list.remotes.remove(at);
                removed.token.into_iter().chain(removed.sign_in).collect()
            } else {
                return Err(format!("There's no server called {name:?}."));
            };
        self.save(agent, &checked_text(&list)?)?;
        self.forget(secrets.iter().map(String::as_str));
        self.start(agent, cwd).await;
        Ok(())
    }

    /// Signs in to `agent`'s remote server `name` (ADR-019; TP-MCP-59): the whole OAuth
    /// sign-in through `fetch`, the browser opened with `open`, waiting at most `timeout`. The
    /// sign-in is kept in its own Keychain item, `<agent>.<name>.oauth`, the list names it, and
    /// the servers restart in `cwd`. Only the user starts it. One that fails changes nothing.
    pub async fn sign_in(
        &self,
        agent: &AgentId,
        cwd: &Path,
        name: &str,
        fetch: &dyn Fetch,
        open: &(dyn Fn(&str) -> Result<(), String> + Send + Sync),
        timeout: std::time::Duration,
    ) -> Result<(), String> {
        let url = self.remote_to_sign_in(agent, name)?;
        // The browser can take minutes: the list isn't held while it does.
        let signed = oauth::sign_in(fetch, &url, open, timeout)
            .await
            .map_err(|e| sentence(&e.to_string()))?;
        let _one = self.editing.lock().await;
        let mut list = self.load_list(agent)?;
        let Some(remote) = list
            .remotes
            .iter_mut()
            .find(|remote| remote.name == name && remote.url == url && remote.token.is_none())
        else {
            return Err(format!(
                "{name} changed while you were signing in. Try again."
            ));
        };
        let item = format!("{agent}.{name}.oauth");
        remote.sign_in = Some(item.clone());
        let text = checked_text(&list)?;
        KeychainSignIns::new(Arc::clone(&self.secrets))
            .set(&item, &signed)
            .map_err(|e| format!("Couldn't keep the sign-in in the Keychain: {e}"))?;
        if let Err(why) = self.save(agent, &text) {
            self.forget(std::iter::once(item.as_str()));
            return Err(why);
        }
        self.start(agent, cwd).await;
        Ok(())
    }

    /// The address of `agent`'s remote server `name`, if it's one that can be signed in to.
    fn remote_to_sign_in(&self, agent: &AgentId, name: &str) -> Result<String, String> {
        let list = self.load_list(agent)?;
        let remote = list
            .remotes
            .iter()
            .find(|remote| remote.name == name)
            .ok_or_else(|| format!("There's no remote server called {name:?}."))?;
        if remote.token.is_some() {
            return Err(format!(
                "{name} uses a token, so there's nothing to sign in to. Remove it and add it again without one to sign in."
            ));
        }
        Ok(remote.url.clone())
    }

    /// Signs out of `agent`'s remote server `name`: deletes its sign-in from the Keychain and
    /// the list, and restarts the servers in `cwd`.
    pub async fn sign_out(&self, agent: &AgentId, cwd: &Path, name: &str) -> Result<(), String> {
        let _one = self.editing.lock().await;
        let mut list = self.load_list(agent)?;
        let remote = list
            .remotes
            .iter_mut()
            .find(|remote| remote.name == name)
            .ok_or_else(|| format!("There's no remote server called {name:?}."))?;
        let Some(item) = remote.sign_in.take() else {
            return Ok(());
        };
        self.save(agent, &checked_text(&list)?)?;
        self.forget(std::iter::once(item.as_str()));
        self.start(agent, cwd).await;
        Ok(())
    }

    /// Records `name`'s program as it is now, the user's approval of a changed program (T23),
    /// and starts the list again.
    pub async fn approve(&self, agent: &AgentId, cwd: &Path, name: &str) -> Result<(), String> {
        let _one = self.editing.lock().await;
        let mut list = self.load_list(agent)?;
        if list.remotes.iter().any(|remote| remote.name == name) {
            return Err(format!(
                "{name} is a remote server: there's no program on this Mac to approve."
            ));
        }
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
        let list = match self.load_list(agent) {
            Ok(list) => list,
            Err(why) => {
                return McpAgentView {
                    agent: agent.as_str().to_owned(),
                    agent_name: agent_name.to_owned(),
                    servers: Vec::new(),
                    remotes: Vec::new(),
                    problem: Some(why),
                };
            }
        };
        let status = self.hub.status(agent);
        let found = |name: &str| status.iter().find(|s| s.name == name);
        let servers = list
            .servers
            .into_iter()
            .map(|config| {
                let found = found(&config.name);
                McpServerView {
                    trusted: !policy.mcp_taints(&config.name),
                    running: found.is_some_and(|s| s.problem.is_none()),
                    problem: found.and_then(|s| s.problem.clone()),
                    tools: tool_views(found, policy),
                    secrets: config.secrets.keys().cloned().collect(),
                    program: config.program.display().to_string(),
                    args: config.args,
                    name: config.name,
                }
            })
            .collect();
        let remotes = list
            .remotes
            .into_iter()
            .map(|remote| {
                let found = found(&remote.name);
                McpRemoteView {
                    trusted: !policy.mcp_taints(&remote.name),
                    running: found.is_some_and(|s| s.problem.is_none()),
                    problem: found.and_then(|s| s.problem.clone()),
                    tools: tool_views(found, policy),
                    has_token: remote.token.is_some(),
                    signed_in: remote.sign_in.is_some(),
                    url: remote.url,
                    name: remote.name,
                }
            })
            .collect();
        McpAgentView {
            agent: agent.as_str().to_owned(),
            agent_name: agent_name.to_owned(),
            servers,
            remotes,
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

/// A running server's tools as the settings show them, under `policy`.
fn tool_views(found: Option<&ServerStatus>, policy: &Policy) -> Vec<McpToolView> {
    found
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
        .unwrap_or_default()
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

/// One of an agent's remote servers, as the settings show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct McpRemoteView {
    /// Its name.
    pub name: String,
    /// Its address: the only place its token is sent.
    pub url: String,
    /// Whether it has a token in the Keychain. Never the token.
    pub has_token: bool,
    /// Whether it's signed in (its sign-in is in the Keychain). Never a token.
    pub signed_in: bool,
    /// Whether its output is trusted (it doesn't taint the run).
    pub trusted: bool,
    /// Whether it's connected.
    pub running: bool,
    /// Why it didn't connect, if it didn't.
    pub problem: Option<String>,
    /// Its tools while it's connected.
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
    /// Its servers on this Mac, in the list's order.
    pub servers: Vec<McpServerView>,
    /// Its remote servers, in the list's order.
    pub remotes: Vec<McpRemoteView>,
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

/// Sign-ins kept in the Keychain (ADR-019): each in its own MCP item, as base64url of its JSON,
/// so it's one printable value like any token.
pub struct KeychainSignIns(Arc<dyn McpSecrets>);

impl KeychainSignIns {
    /// Sign-ins in `secrets`.
    pub fn new(secrets: Arc<dyn McpSecrets>) -> Self {
        Self(secrets)
    }
}

impl SignIns for KeychainSignIns {
    fn get(&self, item: &str) -> Result<Option<SignIn>, String> {
        use base64::Engine;
        let Some(secret) = self.0.get_mcp(item).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let json = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(secret.expose())
            .map_err(|_| "the kept sign-in can't be read".to_owned())?;
        let json =
            String::from_utf8(json).map_err(|_| "the kept sign-in can't be read".to_owned())?;
        SignIn::from_json(&json)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    fn set(&self, item: &str, sign_in: &SignIn) -> Result<(), String> {
        use base64::Engine;
        let json = sign_in.to_json().map_err(|e| e.to_string())?;
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json);
        let secret =
            Secret::token(encoded).map_err(|e| format!("the sign-in can't be kept: {e}"))?;
        self.0.set_mcp(item, &secret).map_err(|e| e.to_string())
    }
}

/// A remote server to add.
#[derive(Clone, PartialEq, Eq, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpRemoteForm {
    /// Its name: 1 to 64 of a-z, 0-9, - and _.
    pub name: String,
    /// Its address: HTTPS, or plain HTTP only to this Mac.
    pub url: String,
    /// Its token, if it needs one: sent as a bearer token to `url` only, kept in the Keychain.
    pub token: Option<String>,
}

impl std::fmt::Debug for McpRemoteForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpRemoteForm")
            .field("name", &self.name)
            .field("url", &self.url)
            .field("token", &self.token.as_ref().map(|_| "…"))
            .finish()
    }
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

/// Adds a remote server to an agent and starts it.
#[tauri::command]
pub async fn add_mcp_remote(
    app: AppHandle,
    agent: String,
    remote: McpRemoteForm,
) -> Result<Vec<McpAgentView>, String> {
    let card = card(&app, &agent)?;
    let cwd = folder(&app, &card)?;
    servers(&app).add_remote(&card.id, &cwd, remote).await?;
    Ok(views(&app))
}

/// Signs in to an agent's remote server in the browser (ADR-019). Waits for the user to finish,
/// at most five minutes.
#[tauri::command]
pub async fn sign_in_mcp_remote(
    app: AppHandle,
    agent: String,
    name: String,
) -> Result<Vec<McpAgentView>, String> {
    let card = card(&app, &agent)?;
    let cwd = folder(&app, &card)?;
    let fetch =
        corral_tools::mcp::ReqwestHttp::new().map_err(|e| format!("No HTTPS client: {e}"))?;
    let open = |url: &str| crate::chatgpt_signin::open_url(url);
    servers(&app)
        .sign_in(&card.id, &cwd, &name, &fetch, &open, oauth::SIGN_IN_TIMEOUT)
        .await?;
    Ok(views(&app))
}

/// Signs out of an agent's remote server: deletes its sign-in.
#[tauri::command]
pub async fn sign_out_mcp_remote(
    app: AppHandle,
    agent: String,
    name: String,
) -> Result<Vec<McpAgentView>, String> {
    let card = card(&app, &agent)?;
    let cwd = folder(&app, &card)?;
    servers(&app).sign_out(&card.id, &cwd, &name).await?;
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
