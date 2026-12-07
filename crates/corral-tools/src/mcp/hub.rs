//! Each agent's MCP servers, kept running (TP-MCP-31..36). [`Hub::set`] starts an agent's
//! servers (stopping the ones it had) when its list changes, and moves its version on so the
//! agent is built again for its next run; [`Hub::offer`] puts the running servers' tools on the
//! agent's gateway. A server that won't start is said and skipped; the others still work.
//! [`ProcessConnector`] starts real servers: the secrets read from the Keychain at launch, the
//! program run only while its SHA-256 matches.

use super::http::{Http, ReqwestHttp};
use super::oauth::{self, Fetch, SignIn};
use super::rpc::one_line;
use super::{
    McpClient, McpCommand, McpError, McpList, McpProcess, McpTool, RemoteConfig, ServerConfig,
    ToolList, offer,
};
use crate::child::Reaper;
use crate::{BoxFuture, ToolGateway};
use corral_core::ids::AgentId;
use corral_policy::Policy;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Reads a Keychain item's value by its name. An error says why, never the value.
pub type SecretLookup = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// How long a stopped server has before it's killed.
const STOP_GRACE: Duration = Duration::from_secs(1);

/// A server that started: its session, its tools, and its process if it has one.
pub struct Connected {
    /// The session.
    pub client: Arc<McpClient>,
    /// The tools it offered.
    pub tools: ToolList,
    /// The process, stopped when the server is.
    pub process: Option<McpProcess>,
}

/// Starts a server.
pub trait Connector: Send + Sync + 'static {
    /// Starts `config`'s server in `cwd`, or says why it couldn't.
    fn start(
        &self,
        config: &ServerConfig,
        cwd: &Path,
    ) -> BoxFuture<'static, Result<Connected, String>>;

    /// Connects to `remote`'s server over streamable HTTP, or says why it couldn't. A connector
    /// that can't reach the network says so.
    fn start_remote(&self, remote: &RemoteConfig) -> BoxFuture<'static, Result<Connected, String>> {
        let name = remote.name.clone();
        Box::pin(async move {
            Err(format!(
                "{name} is remote, and this connector can't reach the network"
            ))
        })
    }
}

struct Running {
    name: String,
    client: Arc<McpClient>,
    tools: ToolList,
}

/// How one of an agent's servers is doing, for the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerStatus {
    /// Its name.
    pub name: String,
    /// The tools it offers while it runs; none when it didn't start.
    pub tools: Vec<McpTool>,
    /// Why it didn't start, if it didn't.
    pub problem: Option<String>,
}

#[derive(Default)]
struct AgentServers {
    configs: Vec<ServerConfig>,
    remotes: Vec<RemoteConfig>,
    cwd: PathBuf,
    running: Vec<Running>,
    processes: Vec<McpProcess>,
    /// Server name and why it didn't start.
    problems: Vec<(String, String)>,
    version: u64,
}

/// Every agent's MCP servers.
pub struct Hub {
    connector: Arc<dyn Connector>,
    agents: Mutex<HashMap<AgentId, AgentServers>>,
    /// One change at a time, so two lists for an agent never start at once.
    changing: tokio::sync::Mutex<()>,
    versions: AtomicU64,
}

impl Hub {
    /// A hub starting servers through `connector`.
    pub fn new(connector: Arc<dyn Connector>) -> Arc<Self> {
        Arc::new(Self {
            connector,
            agents: Mutex::new(HashMap::new()),
            changing: tokio::sync::Mutex::new(()),
            versions: AtomicU64::new(0),
        })
    }

    /// Gives `agent` the servers on this Mac in `configs` and no remote ones: see
    /// [`Hub::set_list`].
    pub async fn set(&self, agent: &AgentId, cwd: &Path, configs: Vec<ServerConfig>) {
        self.set_list(
            agent,
            cwd,
            McpList {
                servers: configs,
                remotes: Vec::new(),
            },
        )
        .await;
    }

    /// Gives `agent` the servers in `list`, those on this Mac run in `cwd`: the ones it had
    /// stop, and these start. The same list in the same folder changes nothing.
    pub async fn set_list(&self, agent: &AgentId, cwd: &Path, list: McpList) {
        let McpList {
            servers: configs,
            remotes,
        } = list;
        let _one_at_a_time = self.changing.lock().await;
        let old = {
            let Ok(mut agents) = self.agents.lock() else {
                eprintln!("corral: the MCP servers' state is poisoned; nothing changed");
                return;
            };
            let current = agents.entry(agent.clone()).or_default();
            if current.version > 0
                && current.configs == configs
                && current.remotes == remotes
                && current.cwd == cwd
            {
                return;
            }
            current.running.clear();
            std::mem::take(&mut current.processes)
        };
        for mut process in old {
            process.stop(STOP_GRACE).await;
        }
        let starts: Vec<_> = configs
            .iter()
            .map(|config| {
                let start = self.connector.start(config, cwd);
                (config.name.clone(), tokio::spawn(start))
            })
            .chain(remotes.iter().map(|remote| {
                let start = self.connector.start_remote(remote);
                (remote.name.clone(), tokio::spawn(start))
            }))
            .collect();
        let mut next = AgentServers {
            configs,
            remotes,
            cwd: cwd.to_path_buf(),
            ..AgentServers::default()
        };
        for (name, start) in starts {
            match start.await {
                Ok(Ok(connected)) => {
                    next.running.push(Running {
                        name: name.clone(),
                        client: connected.client,
                        tools: connected.tools,
                    });
                    next.processes.extend(connected.process);
                }
                Ok(Err(why)) => next.problems.push((name, why)),
                Err(e) => next.problems.push((name, e.to_string())),
            }
        }
        next.version = self.versions.fetch_add(1, Ordering::Relaxed) + 1;
        match self.agents.lock() {
            Ok(mut agents) => {
                agents.insert(agent.clone(), next);
            }
            Err(_) => eprintln!("corral: the MCP servers' state is poisoned; {agent}'s are lost"),
        }
    }

    /// Puts `agent`'s running servers' tools on `gateway`, trusted or not by `policy`. Returns
    /// what's missing and why: servers that didn't start, and tools that couldn't be offered.
    pub fn offer(
        &self,
        agent: &AgentId,
        gateway: &mut ToolGateway,
        policy: &Policy,
    ) -> Vec<String> {
        let Ok(agents) = self.agents.lock() else {
            return vec!["the MCP servers' state is poisoned, so none is offered".into()];
        };
        let Some(servers) = agents.get(agent) else {
            return Vec::new();
        };
        let mut said = said_problems(&servers.problems);
        for running in &servers.running {
            said.extend(offer(
                gateway,
                Arc::clone(&running.client),
                &running.tools,
                policy,
            ));
        }
        said
    }

    /// A number that moves on whenever `agent`'s servers change: 0 before they're first set.
    /// A poisoned state reads as `u64::MAX`, so the agent is built again rather than kept.
    pub fn version(&self, agent: &AgentId) -> u64 {
        match self.agents.lock() {
            Ok(agents) => agents.get(agent).map_or(0, |s| s.version),
            Err(_) => u64::MAX,
        }
    }

    /// Why `agent`'s servers that didn't start didn't.
    pub fn problems(&self, agent: &AgentId) -> Vec<String> {
        match self.agents.lock() {
            Ok(agents) => agents
                .get(agent)
                .map(|s| said_problems(&s.problems))
                .unwrap_or_default(),
            Err(_) => vec!["the MCP servers' state is poisoned".into()],
        }
    }

    /// How each of `agent`'s servers is doing: running with its tools, or why it didn't start.
    pub fn status(&self, agent: &AgentId) -> Vec<ServerStatus> {
        let Ok(agents) = self.agents.lock() else {
            return Vec::new();
        };
        let Some(servers) = agents.get(agent) else {
            return Vec::new();
        };
        let running = servers.running.iter().map(|r| ServerStatus {
            name: r.name.clone(),
            tools: r.tools.tools.clone(),
            problem: None,
        });
        let stopped = servers.problems.iter().map(|(name, why)| ServerStatus {
            name: name.clone(),
            tools: Vec::new(),
            problem: Some(why.clone()),
        });
        running.chain(stopped).collect()
    }

    /// Kills every server at once, without waiting (the app is quitting: a server runs in its own
    /// process group, so it would outlive Corral otherwise). Every agent's version moves on.
    pub fn kill_all(&self) {
        let killed: Vec<McpProcess> = match self.agents.lock() {
            Ok(mut agents) => agents
                .values_mut()
                .flat_map(|servers| {
                    servers.running.clear();
                    servers.version = self.versions.fetch_add(1, Ordering::Relaxed) + 1;
                    std::mem::take(&mut servers.processes)
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        // Dropping a process kills its group.
        drop(killed);
    }

    /// Stops every server (the app is quitting).
    pub async fn stop_all(&self) {
        let processes: Vec<McpProcess> = match self.agents.lock() {
            Ok(mut agents) => agents
                .values_mut()
                .flat_map(|servers| {
                    servers.running.clear();
                    std::mem::take(&mut servers.processes)
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        for mut process in processes {
            process.stop(STOP_GRACE).await;
        }
    }
}

fn said_problems(problems: &[(String, String)]) -> Vec<String> {
    problems
        .iter()
        .map(|(name, why)| format!("{name} didn't start: {why}"))
        .collect()
}

/// Where OAuth sign-ins are kept (the Keychain in the app): each in its own item, as the
/// agent's list names it (ADR-019).
pub trait SignIns: Send + Sync {
    /// The sign-in in `item`, if there is one.
    fn get(&self, item: &str) -> Result<Option<SignIn>, String>;
    /// Keeps `sign_in` in `item`, replacing what was there.
    fn set(&self, item: &str, sign_in: &SignIn) -> Result<(), String>;
}

/// Starts servers as child processes ([`McpProcess`]) with `parent`'s environment scrubbed and
/// their secrets read through `lookup` at launch.
pub struct ProcessConnector {
    lookup: SecretLookup,
    parent: Vec<(String, String)>,
    /// How remote servers are reached: HTTPS unless a test gives another.
    http: Option<Arc<dyn Http>>,
    /// Where sign-ins are kept and how their tokens are refreshed.
    oauth: Option<(Arc<dyn SignIns>, Arc<dyn Fetch>)>,
    /// What takes a local server down if Corral dies (TP-MCP-101), or why there's nothing, in
    /// which case local servers don't start. None: no reaper (tests).
    reaper: Option<Result<Reaper, String>>,
}

impl ProcessConnector {
    /// A connector reading secrets through `lookup`, passing on [`super::PASSED_ON`] from
    /// `parent`.
    pub fn new(lookup: SecretLookup, parent: Vec<(String, String)>) -> Self {
        Self {
            lookup,
            parent,
            http: None,
            oauth: None,
            reaper: None,
        }
    }

    /// The same, with `reaper` watching each local server, so it's taken down if Corral dies
    /// (T26, TP-MCP-101). The app passes [`Reaper::this_executable`]; if that failed, local
    /// servers don't start.
    pub fn with_reaper(self, reaper: Result<Reaper, String>) -> Self {
        Self {
            reaper: Some(reaper),
            ..self
        }
    }

    /// The same, connecting signed-in remote servers with the sign-ins in `sign_ins` and
    /// refreshing their tokens through `fetch` (TP-MCP-95..97).
    pub fn with_oauth(self, sign_ins: Arc<dyn SignIns>, fetch: Arc<dyn Fetch>) -> Self {
        Self {
            oauth: Some((sign_ins, fetch)),
            ..self
        }
    }

    /// The same, reaching remote servers through `http`.
    pub fn with_http(self, http: Arc<dyn Http>) -> Self {
        Self {
            http: Some(http),
            ..self
        }
    }
}

impl Connector for ProcessConnector {
    fn start(
        &self,
        config: &ServerConfig,
        cwd: &Path,
    ) -> BoxFuture<'static, Result<Connected, String>> {
        let mut secrets = Vec::with_capacity(config.secrets.len());
        for (var, item) in &config.secrets {
            match (self.lookup)(item) {
                Ok(value) => secrets.push((var.clone(), value)),
                Err(why) => {
                    let why = format!("{var} couldn't be read from the Keychain: {why}");
                    return Box::pin(async move { Err(why) });
                }
            }
        }
        let command = McpCommand {
            program: config.program.clone(),
            sha256: config.sha256.clone(),
            args: config.args.clone(),
            cwd: cwd.to_path_buf(),
            secrets,
        };
        let (name, parent) = (config.name.clone(), self.parent.clone());
        let reaper = match &self.reaper {
            None => None,
            Some(Ok(reaper)) => Some(reaper.clone()),
            Some(Err(why)) => {
                let why = format!(
                    "{name} didn't start, because nothing could stop it if Corral quit unexpectedly: {why}"
                );
                return Box::pin(async move { Err(why) });
            }
        };
        Box::pin(async move {
            let (mut process, stdout, stdin) =
                McpProcess::spawn_with(&command, parent, reaper.as_ref())
                    .map_err(|e| e.to_string())?;
            let started = async {
                let (client, _) = McpClient::connect(&name, stdout, stdin).await?;
                let tools = client.tools().await?;
                Ok::<_, super::McpError>((client, tools))
            }
            .await;
            match started {
                Ok((client, tools)) => Ok(Connected {
                    client: Arc::new(client),
                    tools,
                    process: Some(process),
                }),
                Err(e) => {
                    process.stop(STOP_GRACE).await;
                    let said = one_line(&process.stderr_tail(), 280);
                    Err(if said.is_empty() {
                        e.to_string()
                    } else {
                        format!("{e} ({said})")
                    })
                }
            }
        })
    }

    fn start_remote(&self, remote: &RemoteConfig) -> BoxFuture<'static, Result<Connected, String>> {
        let token = match &remote.token {
            None => None,
            Some(item) => match (self.lookup)(item) {
                Ok(token) => Some(token),
                Err(why) => {
                    let why = format!("its token couldn't be read from the Keychain: {why}");
                    return Box::pin(async move { Err(why) });
                }
            },
        };
        let http = match &self.http {
            Some(http) => Ok(Arc::clone(http)),
            None => ReqwestHttp::new()
                .map(|http| Arc::new(http) as Arc<dyn Http>)
                .map_err(|e| format!("no HTTPS client: {e}")),
        };
        let oauth = match (&remote.sign_in, &self.oauth) {
            (None, _) => None,
            (Some(item), Some((sign_ins, fetch))) => {
                Some((item.clone(), Arc::clone(sign_ins), Arc::clone(fetch)))
            }
            (Some(_), None) => {
                let why = format!(
                    "{} is signed in, and this connector can't use a sign-in",
                    remote.name
                );
                return Box::pin(async move { Err(why) });
            }
        };
        let (name, url) = (remote.name.clone(), remote.url.clone());
        Box::pin(async move {
            let http = http?;
            let Some((item, sign_ins, fetch)) = oauth else {
                let has_token = token.is_some();
                return match connect_remote(&name, http, &url, token).await {
                    Ok(connected) => Ok(connected),
                    Err(McpError::Unauthorized(_)) if !has_token => Err(format!(
                        "{name} needs a sign-in. Sign in from its settings."
                    )),
                    Err(e) => Err(e.to_string()),
                };
            };
            let mut signed = sign_ins
                .get(&item)
                .map_err(|e| format!("its sign-in couldn't be read from the Keychain: {e}"))?
                .ok_or_else(|| format!("Sign in to {name} from its settings."))?;
            let mut refreshed = false;
            if signed.expired(now()) {
                signed = renew(&name, &item, &signed, sign_ins.as_ref(), fetch.as_ref()).await?;
                refreshed = true;
            }
            let token = Some(signed.access_token().to_owned());
            match connect_remote(&name, Arc::clone(&http), &url, token).await {
                Ok(connected) => Ok(connected),
                Err(McpError::Unauthorized(_)) if !refreshed => {
                    // The server may have revoked the access token early: one refresh, one retry.
                    let signed =
                        renew(&name, &item, &signed, sign_ins.as_ref(), fetch.as_ref()).await?;
                    let token = Some(signed.access_token().to_owned());
                    connect_remote(&name, http, &url, token)
                        .await
                        .map_err(|e| refused(&name, e))
                }
                Err(e) => Err(refused(&name, e)),
            }
        })
    }
}

/// Connects to a remote server and lists its tools.
async fn connect_remote(
    name: &str,
    http: Arc<dyn Http>,
    url: &str,
    token: Option<String>,
) -> Result<Connected, McpError> {
    let (client, _) = McpClient::connect_http(name, http, url, token).await?;
    let tools = client.tools().await?;
    Ok(Connected {
        client: Arc::new(client),
        tools,
        process: None,
    })
}

/// New tokens for `signed`, kept in `item`; or why the user signs in again.
async fn renew(
    name: &str,
    item: &str,
    signed: &SignIn,
    sign_ins: &dyn SignIns,
    fetch: &dyn Fetch,
) -> Result<SignIn, String> {
    let renewed = oauth::refresh(fetch, signed, now()).await.map_err(|e| {
        format!("{name}'s sign-in has ended ({e}). Sign in again from its settings.")
    })?;
    sign_ins
        .set(item, &renewed)
        .map_err(|e| format!("{name}'s new sign-in couldn't be kept in the Keychain: {e}"))?;
    Ok(renewed)
}

/// Why a signed-in server didn't connect: a refusal means signing in again.
fn refused(name: &str, e: McpError) -> String {
    if let McpError::Unauthorized(_) = e {
        format!("{name} refused its sign-in. Sign in again from its settings.")
    } else {
        e.to_string()
    }
}

/// Seconds since 1970; 0 if this Mac's clock is before then, so tokens count as fresh and a
/// refusal still refreshes them.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
