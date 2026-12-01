//! Importing custom agent manifests (M5 item 5; security model T7, T23, T29; TP-MAN-02..04,
//! 07). Two steps, so nothing is added before the user has seen what the agent could do:
//!
//! - **Preview** ([`AgentManifests::preview`]): reads the manifest the user picked (a regular file
//!   of at most 64 KB), checks it (`corral_adapters::manifest`), checks its model has a price
//!   (TP-MAN-03: a budget needs one), refuses a name another agent has, sums up what the agent
//!   could do against the defaults or the agent it would replace, pins each MCP program's
//!   SHA-256 (T23: the import is where launching it is asked), lists the Keychain items its
//!   servers need that aren't there yet (T29), and reads its icon: a PNG inside the manifest's
//!   folder, never through a link out of it. It returns a ticket and adds nothing.
//! - **Import** ([`AgentManifests::import`]), for one ticket, once: the manifest and every program
//!   must still be byte for byte what the preview showed, or nothing is added. Then the agent's
//!   folder, `<app data>/agents/custom-<name>/`, gets `corral-agent.toml` (the manifest as it
//!   was), `mcp-servers.toml` (its servers, pinned) and `icon.png`, each written to a temp file
//!   and renamed.

use corral_adapters::catalog;
use corral_adapters::logos::{LogoFormat, check_logo};
use corral_adapters::manifest::{Change, MAX_MANIFEST, Manifest};
use corral_core::agent_name::AgentName;
use corral_secrets::{McpSecrets, Provider};
use corral_tools::mcp::{McpList, ServerConfig, list_from_toml, servers_to_toml, sha256_file};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A custom agent's ID starts with this.
pub const CUSTOM_PREFIX: &str = "custom-";
/// The manifest's file in an agent's folder.
const MANIFEST_FILE: &str = "corral-agent.toml";
/// Its pinned MCP servers.
const SERVERS_FILE: &str = "mcp-servers.toml";
/// Its icon.
const ICON_FILE: &str = "icon.png";
/// The largest icon read.
const MAX_ICON: u64 = 1024 * 1024;

/// One line of a preview's summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    /// What it is, in plain words.
    pub text: String,
    /// How it compares with before.
    pub change: ChangeView,
}

/// How a line compares with the defaults or the agent it replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
pub enum ChangeView {
    /// New.
    Added,
    /// Lets the agent do more.
    Wider,
    /// Lets it do less.
    Narrower,
    /// The same.
    Unchanged,
    /// Gone.
    Removed,
}

impl From<Change> for ChangeView {
    fn from(change: Change) -> Self {
        match change {
            Change::Added => Self::Added,
            Change::Wider => Self::Wider,
            Change::Narrower => Self::Narrower,
            Change::Unchanged => Self::Unchanged,
            Change::Removed => Self::Removed,
        }
    }
}

/// An MCP server the agent would launch, pinned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct PreviewServer {
    /// Its name.
    pub name: String,
    /// Its program.
    pub program: String,
    /// The program's SHA-256 now, lowercase hex.
    pub sha256: String,
}

/// What importing a manifest would add.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ManifestPreview {
    /// Imports this preview, once.
    pub ticket: String,
    /// The agent's ID.
    pub agent: String,
    /// Its name.
    pub name: String,
    /// Who runs its model.
    pub provider: String,
    /// Its model.
    pub model: String,
    /// What it's told it is.
    pub persona: String,
    /// Whether it replaces an imported agent of the same name.
    pub replaces: bool,
    /// Whether it lets the agent do anything more than before.
    pub widens: bool,
    /// What it could do, line by line.
    pub items: Vec<PreviewItem>,
    /// The programs it would launch.
    pub servers: Vec<PreviewServer>,
    /// Whether its icon will be imported.
    pub has_icon: bool,
    /// The Keychain items its servers need that aren't there yet.
    pub missing_secrets: Vec<String>,
    /// Anything else to know, in plain words.
    pub notes: Vec<String>,
}

/// An imported agent as the main window shows it: read-only, as its manifest says (TP-MAN-08).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct CustomAgentView {
    /// Its ID, `custom-<name>`.
    pub agent: String,
    /// Its name.
    pub name: String,
    /// Who runs its model.
    pub provider: String,
    /// Its model.
    pub model: String,
    /// What it's told it is.
    pub persona: String,
    /// What it can do against the defaults, line by line.
    pub items: Vec<PreviewItem>,
    /// The programs it launches, as pinned at its import.
    pub servers: Vec<PreviewServer>,
    /// Whether it has an icon.
    pub has_icon: bool,
    /// Whether its provider's key is connected, so it's in the corral.
    pub key_connected: bool,
}

/// An imported agent.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedAgent {
    /// Its ID, `custom-<name>`.
    pub agent: String,
    /// Its manifest, as checked when it was read back.
    pub manifest: Manifest,
    /// Its folder.
    pub folder: PathBuf,
}

impl ImportedAgent {
    /// Its icon, if its import kept one.
    pub fn icon(&self) -> Option<PathBuf> {
        let icon = self.folder.join(ICON_FILE);
        icon.is_file().then_some(icon)
    }
}

/// What a preview pinned, to check at import.
struct Pending {
    path: PathBuf,
    agent: String,
    text_sha: String,
    servers: Vec<ServerConfig>,
    icon: Option<Vec<u8>>,
}

/// The imported agents in `<app data>/agents`, and the previews waiting to be imported.
pub struct AgentManifests {
    dir: PathBuf,
    secrets: Arc<dyn McpSecrets>,
    pending: Mutex<HashMap<String, Pending>>,
    next: AtomicU64,
}

impl AgentManifests {
    /// The imported agents in `dir`, checking secrets in `secrets`.
    pub fn new(dir: impl Into<PathBuf>, secrets: Arc<dyn McpSecrets>) -> Self {
        Self {
            dir: dir.into(),
            secrets,
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
        }
    }

    /// Reads and checks the manifest at `path`, and sums up what importing it would add. `taken`
    /// are the names of the corral's other agents. Adds nothing.
    pub fn preview(&self, path: &Path, taken: &[String]) -> Result<ManifestPreview, String> {
        let text = read_manifest(path)?;
        let manifest = Manifest::from_toml(&text).map_err(|e| sentence(&e.to_string()))?;
        check_model(&manifest)?;
        if let Some(other) = taken.iter().find(|name| manifest.name.same_as(name)) {
            return Err(format!("There's already an agent called {other}."));
        }
        let agent = agent_id(&manifest.name);
        let before = self.load(&agent)?;

        let mut servers = Vec::new();
        for server in &manifest.mcp_servers {
            let sha = sha256_file(&server.program).map_err(|e| {
                format!(
                    "{}'s program {} can't be read: {e}",
                    server.name,
                    server.program.display()
                )
            })?;
            servers.push(server.clone().pinned(sha));
        }

        let mut notes = Vec::new();
        let folder = path.parent().unwrap_or(Path::new("/"));
        let icon = match &manifest.icon {
            None => None,
            Some(icon) => match read_icon(folder, icon) {
                Ok(bytes) => Some(bytes),
                Err(why) => {
                    notes.push(format!(
                        "Its icon isn't imported: {why}. The agent shows its initials instead."
                    ));
                    None
                }
            },
        };

        let mut missing_secrets = Vec::new();
        for item in servers.iter().flat_map(|s| s.secrets.values()) {
            let present = self
                .secrets
                .get_mcp(item)
                .map_err(|e| format!("Couldn't check the Keychain for {item}: {e}"))?
                .is_some();
            if !present && !missing_secrets.contains(item) {
                missing_secrets.push(item.clone());
            }
        }
        if !missing_secrets.is_empty() {
            notes.push(
                "Its MCP servers won't start until their secrets are in the Keychain.".into(),
            );
        }

        let summary = manifest.summary(before.as_ref().map(|b| &b.manifest));
        let ticket = format!("preview-{}", self.next.fetch_add(1, Ordering::SeqCst));
        let preview = ManifestPreview {
            ticket: ticket.clone(),
            agent: agent.clone(),
            name: manifest.name.as_str().to_owned(),
            provider: manifest.provider.display_name().to_owned(),
            model: manifest.model.clone(),
            persona: manifest.persona.clone(),
            replaces: before.is_some(),
            widens: summary.widens(),
            items: summary
                .items
                .into_iter()
                .map(|item| PreviewItem {
                    text: item.text,
                    change: item.change.into(),
                })
                .collect(),
            servers: servers
                .iter()
                .map(|s| PreviewServer {
                    name: s.name.clone(),
                    program: s.program.display().to_string(),
                    sha256: s.sha256.clone(),
                })
                .collect(),
            has_icon: icon.is_some(),
            missing_secrets,
            notes,
        };
        let pending = Pending {
            path: path.to_path_buf(),
            agent,
            text_sha: sha256(text.as_bytes()),
            servers,
            icon,
        };
        self.pending
            .lock()
            .map_err(|_| "The previews' state is poisoned.".to_owned())?
            .insert(ticket, pending);
        Ok(preview)
    }

    /// Imports the preview `ticket` showed, if the manifest and its programs are still exactly
    /// what it showed. A ticket imports once.
    pub fn import(&self, ticket: &str) -> Result<ImportedAgent, String> {
        let pending = self
            .pending
            .lock()
            .map_err(|_| "The previews' state is poisoned.".to_owned())?
            .remove(ticket)
            .ok_or_else(|| "That preview is gone. Choose the manifest again.".to_owned())?;
        let text = read_manifest(&pending.path)?;
        if sha256(text.as_bytes()) != pending.text_sha {
            return Err("The manifest changed since you reviewed it. Choose it again to review the new one.".into());
        }
        for server in &pending.servers {
            let now = sha256_file(&server.program)
                .map_err(|e| format!("{}'s program can't be read: {e}", server.name))?;
            if now != server.sha256 {
                return Err(format!(
                    "{}'s program {} changed since you reviewed it. Choose the manifest again.",
                    server.name,
                    server.program.display()
                ));
            }
        }
        let manifest = Manifest::from_toml(&text).map_err(|e| sentence(&e.to_string()))?;
        let servers = servers_to_toml(&pending.servers)
            .map_err(|e| format!("Its MCP servers can't be saved: {e}"))?;

        let folder = self.dir.join(&pending.agent);
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("Couldn't make {}: {e}", folder.display()))?;
        write_file(&folder, SERVERS_FILE, servers.as_bytes())?;
        match &pending.icon {
            Some(bytes) => write_file(&folder, ICON_FILE, bytes)?,
            None => remove_if_there(&folder.join(ICON_FILE))?,
        }
        // The manifest last: an agent's folder counts once it's there.
        write_file(&folder, MANIFEST_FILE, text.as_bytes())?;
        Ok(ImportedAgent {
            agent: pending.agent,
            manifest,
            folder,
        })
    }

    /// The imported agents, by ID. An agent whose manifest can't be read is an error, never
    /// skipped quietly.
    pub fn list(&self) -> Result<Vec<ImportedAgent>, String> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("Couldn't read {}: {e}", self.dir.display())),
        };
        let mut agents = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| format!("Couldn't read {}: {e}", self.dir.display()))?;
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !custom_id_ok(&id) {
                continue;
            }
            if let Some(agent) = self.load(&id)? {
                agents.push(agent);
            }
        }
        agents.sort_by(|a, b| a.agent.cmp(&b.agent));
        Ok(agents)
    }

    /// Removes the imported agent `agent`: its folder and everything in it.
    pub fn remove(&self, agent: &str) -> Result<(), String> {
        if !custom_id_ok(agent) {
            return Err(format!("{agent:?} isn't an imported agent."));
        }
        let folder = self.dir.join(agent);
        if !folder.join(MANIFEST_FILE).is_file() {
            return Err(format!("There's no imported agent {agent:?}."));
        }
        std::fs::remove_dir_all(&folder)
            .map_err(|e| format!("Couldn't remove {}: {e}", folder.display()))
    }

    /// The imported agent `agent`, if there's one: none for an ID that isn't a custom agent's.
    pub fn get(&self, agent: &str) -> Result<Option<ImportedAgent>, String> {
        if !custom_id_ok(agent) {
            return Ok(None);
        }
        self.load(agent)
    }

    /// The imported agents as the main window shows them, with `connected` the providers whose
    /// keys are connected. A manifest that can't be read is an error, never skipped.
    pub fn views(&self, connected: &[Provider]) -> Result<Vec<CustomAgentView>, String> {
        let mut views = Vec::new();
        for agent in self.list()? {
            let servers = self.servers(&agent)?;
            let summary = agent.manifest.summary(None);
            views.push(CustomAgentView {
                name: agent.manifest.name.as_str().to_owned(),
                provider: agent.manifest.provider.display_name().to_owned(),
                model: agent.manifest.model.clone(),
                persona: agent.manifest.persona.clone(),
                items: summary
                    .items
                    .into_iter()
                    .map(|item| PreviewItem {
                        text: item.text,
                        change: item.change.into(),
                    })
                    .collect(),
                servers: servers
                    .servers
                    .iter()
                    .map(|s| PreviewServer {
                        name: s.name.clone(),
                        program: s.program.display().to_string(),
                        sha256: s.sha256.clone(),
                    })
                    .collect(),
                has_icon: agent.icon().is_some(),
                key_connected: connected.contains(&agent.manifest.provider),
                agent: agent.agent,
            });
        }
        Ok(views)
    }

    /// The MCP servers `agent`'s import pinned (T23).
    pub fn servers(&self, agent: &ImportedAgent) -> Result<McpList, String> {
        let path = agent.folder.join(SERVERS_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(McpList::default()),
            Err(e) => return Err(format!("Couldn't read {}: {e}", path.display())),
        };
        list_from_toml(&text).map_err(|e| format!("{} can't be used: {e}", path.display()))
    }

    /// The imported agent `agent`, if there's one.
    fn load(&self, agent: &str) -> Result<Option<ImportedAgent>, String> {
        let folder = self.dir.join(agent);
        let path = folder.join(MANIFEST_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Couldn't read {}: {e}", path.display())),
        };
        let manifest = Manifest::from_toml(&text)
            .map_err(|e| format!("{} can't be used: {e}", path.display()))?;
        Ok(Some(ImportedAgent {
            agent: agent.to_owned(),
            manifest,
            folder,
        }))
    }
}

/// `custom-<name>`: the name lowercased, spaces as dashes.
pub fn agent_id(name: &AgentName) -> String {
    let slug: String = name
        .as_str()
        .chars()
        .map(|c| {
            if c == ' ' {
                '-'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    format!("{CUSTOM_PREFIX}{slug}")
}

/// Whether `id` is one [`agent_id`] makes.
fn custom_id_ok(id: &str) -> bool {
    id.strip_prefix(CUSTOM_PREFIX).is_some_and(|slug| {
        !slug.is_empty()
            && slug.len() <= 64
            && slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    })
}

/// The model must be one Corral has a price for, so the budget can hold it (TP-MAN-03).
fn check_model(manifest: &Manifest) -> Result<(), String> {
    let models = catalog::models(manifest.provider);
    if models.is_empty() {
        return Err(format!(
            "Corral has no prices for {}'s models yet, so it can't keep a budget for this agent.",
            manifest.provider.display_name()
        ));
    }
    if catalog::model_choice(manifest.provider, &manifest.model).is_none() {
        let known: Vec<&str> = models.iter().map(|m| m.id).collect();
        return Err(format!(
            "{} isn't a {} model Corral has a price for ({}).",
            manifest.model,
            manifest.provider.display_name(),
            known.join(", ")
        ));
    }
    Ok(())
}

/// The manifest at `path`: a regular file of at most 64 KB, as UTF-8.
fn read_manifest(path: &Path) -> Result<String, String> {
    let shown = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("Couldn't read {shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown} isn't a file."));
    }
    if meta.len() > MAX_MANIFEST as u64 {
        return Err(format!(
            "{shown} is too big to be a manifest (at most 64 KB)."
        ));
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_MANIFEST as u64 + 1).read_to_string(&mut text))
        .map_err(|e| format!("Couldn't read {shown}: {e}"))?;
    Ok(text)
}

/// The icon `icon` in `folder`: a regular file inside it (links out of it aren't followed), at
/// most 1 MB, a PNG.
fn read_icon(folder: &Path, icon: &Path) -> Result<Vec<u8>, String> {
    let root = folder
        .canonicalize()
        .map_err(|_| "its folder can't be read".to_owned())?;
    let path = root
        .join(icon)
        .canonicalize()
        .map_err(|_| "it isn't there".to_owned())?;
    if !path.starts_with(&root) {
        return Err("it's outside the manifest's folder".into());
    }
    let meta = std::fs::metadata(&path).map_err(|_| "it can't be read".to_owned())?;
    if !meta.is_file() || meta.len() > MAX_ICON {
        return Err("it isn't a file of at most 1 MB".into());
    }
    let bytes = std::fs::read(&path).map_err(|_| "it can't be read".to_owned())?;
    match check_logo(&bytes) {
        Ok(LogoFormat::Png) => Ok(bytes),
        Ok(LogoFormat::Ico) | Err(_) => Err("only PNG icons for now".into()),
    }
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Writes `name` in `folder` through a temp file and a rename.
fn write_file(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let path = folder.join(name);
    let temp = folder.join(format!(".{name}.tmp"));
    std::fs::write(&temp, bytes).map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
    std::fs::rename(&temp, &path).map_err(|e| format!("Couldn't write {}: {e}", path.display()))
}

fn remove_if_there(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Couldn't remove {}: {e}", path.display())),
    }
}

/// `text` as a sentence: a capital first letter and a full stop.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let mut out: String = chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_default();
    out.push_str(chars.as_str());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}
