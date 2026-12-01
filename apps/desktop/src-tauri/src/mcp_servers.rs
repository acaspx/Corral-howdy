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

use corral_core::ids::AgentId;
use corral_policy::Policy;
use corral_tools::ToolGateway;
use corral_tools::mcp::{Hub, ServerConfig, servers_from_toml};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Every agent's MCP servers: their lists on disk and the hub that runs them.
pub struct McpServers {
    hub: Arc<Hub>,
    dir: PathBuf,
    /// Why an agent's list couldn't be used, until it can.
    problems: Mutex<HashMap<AgentId, String>>,
}

impl McpServers {
    /// The lists in `dir`, run by `hub`.
    pub fn new(hub: Arc<Hub>, dir: PathBuf) -> Self {
        Self {
            hub,
            dir,
            problems: Mutex::new(HashMap::new()),
        }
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

    /// `agent`'s servers as saved: none without a file, or why the file can't be used.
    pub fn load(&self, agent: &AgentId) -> Result<Vec<ServerConfig>, String> {
        let path = self.path(agent)?;
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("couldn't read {}: {e}", path.display())),
        };
        servers_from_toml(&text).map_err(|e| format!("{} can't be used: {e}", path.display()))
    }

    /// Starts `agent`'s servers in `cwd` as its list says now: a list that can't be used gives
    /// it none, and says why from then on.
    pub async fn start(&self, agent: &AgentId, cwd: &Path) {
        let configs = match self.load(agent) {
            Ok(configs) => {
                self.set_problem(agent, None);
                configs
            }
            Err(why) => {
                eprintln!("corral: {why}; {agent} has no MCP servers");
                self.set_problem(agent, Some(why));
                Vec::new()
            }
        };
        self.hub.set(agent, cwd, configs).await;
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
