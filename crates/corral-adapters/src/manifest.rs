//! Custom agent manifests, `corral-agent.toml` (M5 item 5; docs/01 §4; security model T7, T23,
//! T29; TP-MAN-01, 05, 06, TP-LOGO-02).
//!
//! A manifest may come from anyone, so it's read as untrusted:
//!
//! - **Strict.** Unknown keys anywhere are errors, at most [`MAX_MANIFEST`] bytes, every field
//!   bounded. Only the `native` adapter for now: Corral runs the agent loop and gates every call.
//! - **Its profile** (`[policy] profile = "<name>"` and `[profiles.<name>]`, exactly one) is read
//!   by `corral_policy`, held to the global ceilings like a saved one ([`Policy::checked`]), and
//!   its folders must be inside `~/Corral`. Provider tools it lists need its profile to allow
//!   them.
//! - **Its MCP servers** are checked as the settings check one
//!   ([`corral_tools::mcp::checked_launch`]): absolute programs, and secrets that name Keychain
//!   items, never hold values. Each program is pinned when the agent is added (T23).
//! - **Its icon** is a picture file inside the manifest's folder, copied in when it's added.
//!
//! [`Manifest::summary`] sums up what the agent could do, against the defaults for a new agent
//! or against the agent it would replace (TP-MAN-06), so the import shows it before anything is
//! added.

use crate::agent::ProviderTool;
use crate::catalog;
use corral_core::agent_name::AgentName;
use corral_core::domain::ActionClass;
use corral_policy::{CLASSES, Policy, Profile, Rule};
use corral_secrets::Provider;
use corral_tools::mcp::{ServerLaunch, checked_launch};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

/// The largest manifest read, in bytes.
pub const MAX_MANIFEST: usize = 64 * 1024;
/// The longest persona, in characters.
pub const MAX_PERSONA: usize = 8_000;
/// The longest model ID.
pub const MAX_MODEL: usize = 128;
/// The highest cap a manifest may set, in dollars.
pub const MAX_USD: f64 = 10_000.0;
/// The picture files an icon may be.
const ICON_KINDS: [&str; 5] = ["png", "jpg", "jpeg", "svg", "webp"];
/// The folder every sandbox root must be inside.
const CORRAL_HOME: &str = "~/Corral/";

/// Why a manifest can't be used. Never repeats a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    /// Over [`MAX_MANIFEST`] bytes.
    #[error("the manifest is too big (at most 64 KB)")]
    TooBig,
    /// Not TOML, an unknown key, or a field of the wrong kind.
    #[error("the manifest can't be read: {0}")]
    Parse(String),
    /// A name an agent can't have.
    #[error("the manifest's name: {0}")]
    Name(String),
    /// An adapter manifests can't use yet.
    #[error("the adapter {0:?} can't come from a manifest yet; use \"native\"")]
    Adapter(String),
    /// A provider Corral doesn't know.
    #[error("{0:?} isn't a provider Corral knows (xai, openai, anthropic, meta)")]
    Provider(String),
    /// A model ID that isn't one.
    #[error("the model must be 1 to 128 of letters, digits, and . _ : / -")]
    Model,
    /// A field over its limit.
    #[error("{0} is too long")]
    TooLong(String),
    /// A provider tool that provider doesn't offer Corral, or one listed twice.
    #[error("{0}")]
    ProviderTool(String),
    /// Provider tools listed, and a profile that doesn't allow them.
    #[error("the manifest lists provider tools, and its profile doesn't allow provider_tools")]
    ProviderToolsNotAllowed,
    /// The policy section or the profile can't be used.
    #[error("the manifest's profile: {0}")]
    Profile(String),
    /// A sandbox root outside `~/Corral`.
    #[error("{0:?} isn't a folder inside ~/Corral")]
    Folder(String),
    /// An icon that isn't a picture inside the manifest's folder.
    #[error("the icon {0:?} must be a .png, .jpg, .svg or .webp file inside the manifest's folder")]
    Icon(String),
    /// An MCP server that can't be used.
    #[error("an MCP server: {0}")]
    McpServer(String),
    /// A budget that can't be used.
    #[error("the budget: {0}")]
    Budget(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    name: String,
    adapter: String,
    provider: String,
    model: String,
    #[serde(default)]
    persona: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    provider_tools: Vec<String>,
    #[serde(default)]
    mcp_servers: Vec<ServerFile>,
    #[serde(default)]
    policy: Option<PolicyFile>,
    #[serde(default)]
    profiles: BTreeMap<String, toml::Table>,
    #[serde(default)]
    budget: Option<BudgetFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServerFile {
    name: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyFile {
    profile: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BudgetFile {
    #[serde(default)]
    per_run_usd: Option<f64>,
    #[serde(default)]
    monthly_usd: Option<f64>,
}

/// A checked manifest: everything Corral needs to add the agent.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    /// Its name, also its folder `~/Corral/<name>`.
    pub name: AgentName,
    /// Who runs the model.
    pub provider: Provider,
    /// The model, checked against the provider's list when it's imported (TP-MAN-03).
    pub model: String,
    /// What it's told it is, cleaned.
    pub persona: String,
    /// Its picture, relative to the manifest's folder.
    pub icon: Option<PathBuf>,
    /// Provider-side tools it's given, by name (`web_search`).
    pub provider_tools: Vec<String>,
    /// Its MCP servers, not yet pinned.
    pub mcp_servers: Vec<ServerLaunch>,
    /// Its policy, under the global ceilings.
    pub policy: Policy,
    /// Its cap per run, in micro-USD.
    pub per_run_micro_usd: Option<u64>,
    /// Its monthly cap, in micro-USD.
    pub monthly_micro_usd: Option<u64>,
}

impl Manifest {
    /// Reads and checks a manifest.
    pub fn from_toml(text: &str) -> Result<Self, ManifestError> {
        if text.len() > MAX_MANIFEST {
            return Err(ManifestError::TooBig);
        }
        let file: File =
            toml::from_str(text).map_err(|e| ManifestError::Parse(e.message().to_owned()))?;
        let name = AgentName::new(&file.name).map_err(|e| ManifestError::Name(e.to_string()))?;
        if file.adapter != "native" {
            return Err(ManifestError::Adapter(short(&file.adapter)));
        }
        let provider = Provider::ALL
            .into_iter()
            .find(|p| p.id() == file.provider)
            .ok_or_else(|| ManifestError::Provider(short(&file.provider)))?;
        let model_ok = !file.model.is_empty()
            && file.model.len() <= MAX_MODEL
            && file
                .model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b));
        if !model_ok {
            return Err(ManifestError::Model);
        }
        let persona = cleaned(&file.persona);
        if persona.chars().count() > MAX_PERSONA {
            return Err(ManifestError::TooLong("the persona".into()));
        }
        let icon = file.icon.as_deref().map(checked_icon).transpose()?;

        let offered: Vec<&str> = catalog::provider_tools(provider)
            .iter()
            .map(|tool: &ProviderTool| tool.name())
            .collect();
        let mut provider_tools = Vec::new();
        for tool in file.provider_tools {
            if !offered.contains(&tool.as_str()) {
                return Err(ManifestError::ProviderTool(format!(
                    "{} doesn't offer Corral the provider tool {:?}",
                    provider.display_name(),
                    short(&tool)
                )));
            }
            if provider_tools.contains(&tool) {
                return Err(ManifestError::ProviderTool(format!(
                    "the provider tool {tool:?} is listed twice"
                )));
            }
            provider_tools.push(tool);
        }

        let mut mcp_servers: Vec<ServerLaunch> = Vec::new();
        if file.mcp_servers.len() > corral_tools::mcp::MAX_SERVERS {
            return Err(ManifestError::McpServer(format!(
                "at most {} per agent",
                corral_tools::mcp::MAX_SERVERS
            )));
        }
        for server in file.mcp_servers {
            let launch = checked_launch(server.name, &server.command, server.args, server.secrets)
                .map_err(|e| ManifestError::McpServer(e.to_string()))?;
            if mcp_servers.iter().any(|s| s.name == launch.name) {
                return Err(ManifestError::McpServer(format!(
                    "{} is listed twice",
                    launch.name
                )));
            }
            mcp_servers.push(launch);
        }

        let policy = policy(file.policy, file.profiles)?;
        if !provider_tools.is_empty()
            && policy.effective(ActionClass::ProviderTools).rule != Rule::Allow
        {
            return Err(ManifestError::ProviderToolsNotAllowed);
        }

        let (per_run_micro_usd, monthly_micro_usd) = match file.budget {
            None => (None, None),
            Some(budget) => (
                budget.per_run_usd.map(micro_usd).transpose()?,
                budget.monthly_usd.map(micro_usd).transpose()?,
            ),
        };
        if let (Some(run), Some(month)) = (per_run_micro_usd, monthly_micro_usd)
            && month < run
        {
            return Err(ManifestError::Budget(
                "the monthly cap can't be less than the cap per run".into(),
            ));
        }

        Ok(Self {
            name,
            provider,
            model: file.model,
            persona,
            icon,
            provider_tools,
            mcp_servers,
            policy,
            per_run_micro_usd,
            monthly_micro_usd,
        })
    }

    /// What this agent could do, against `before` (the agent it would replace) or the defaults.
    pub fn summary(&self, before: Option<&Manifest>) -> Summary {
        let mut items = Vec::new();
        let default_policy = Policy::new(Profile::default());
        let was_policy = before.map_or(&default_policy, |b| &b.policy);

        let runs_on =
            |m: &Manifest| format!("Runs on {}, model {}", m.provider.display_name(), m.model);
        let now = runs_on(self);
        match before.map(runs_on) {
            None => items.push(Item::new(now, Change::Added)),
            Some(was) if was == now => items.push(Item::new(now, Change::Unchanged)),
            Some(was) => {
                items.push(Item::new(now, Change::Added));
                items.push(Item::new(was, Change::Removed));
            }
        }

        for class in CLASSES {
            let rule = self.policy.effective(class).rule;
            let was = was_policy.effective(class).rule;
            let default = default_policy.effective(class).rule;
            if before.is_none() && rule == default {
                continue;
            }
            if before.is_some() && rule == was && rule == default {
                continue;
            }
            let change = match rule.cmp(&was) {
                std::cmp::Ordering::Greater => Change::Wider,
                std::cmp::Ordering::Less => Change::Narrower,
                std::cmp::Ordering::Equal => Change::Unchanged,
            };
            items.push(Item::new(
                format!(
                    "{}: {} (by default {}). {}",
                    class_name(class),
                    word(rule),
                    word(default),
                    corral_policy::title(class)
                ),
                change,
            ));
        }

        let sets = |m: Option<&Manifest>| -> Vec<(String, Change)> {
            let Some(m) = m else { return Vec::new() };
            let profile = m.policy.profile();
            let mut out = Vec::new();
            out.extend(m.provider_tools.iter().map(|t| {
                (
                    format!(
                        "Provider tool {t}, run on {}'s servers",
                        m.provider.display_name()
                    ),
                    Change::Added,
                )
            }));
            out.extend(
                profile
                    .sandbox_roots
                    .iter()
                    .map(|r| (format!("Folder {r}"), Change::Added)),
            );
            out.extend(
                profile
                    .net_allow
                    .iter()
                    .map(|d| (format!("Reads {d} without asking"), Change::Added)),
            );
            out.extend(
                m.mcp_servers
                    .iter()
                    .map(|s| (server_text(s), Change::Added)),
            );
            out.extend(profile.mcp_rules().map(|(tool, rule)| {
                (format!("MCP tool {tool}: {}", word(rule)), mcp_change(rule))
            }));
            out.extend(
                profile
                    .mcp_trusted()
                    .map(|s| (format!("Policy trusts {s}'s output"), Change::Wider)),
            );
            if let Some(run) = m.per_run_micro_usd {
                out.push((
                    format!("Spends up to {} a run", dollars(run)),
                    Change::Added,
                ));
            }
            if let Some(month) = m.monthly_micro_usd {
                out.push((
                    format!("Spends up to {} a month", dollars(month)),
                    Change::Added,
                ));
            }
            out
        };
        let now_set = sets(Some(self));
        let was_set = sets(before);
        for (text, change) in &now_set {
            let kept = was_set.iter().any(|(t, _)| t == text);
            let change = if kept { Change::Unchanged } else { *change };
            items.push(Item::new(text.clone(), change));
        }
        for (text, _) in &was_set {
            if !now_set.iter().any(|(t, _)| t == text) {
                items.push(Item::new(text.clone(), Change::Removed));
            }
        }
        Summary { items }
    }
}

/// What an imported agent could do, line by line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The lines, the model first.
    pub items: Vec<Item>,
}

impl Summary {
    /// Whether it lets the agent do anything it couldn't before: a line added or widened. A cap
    /// that's lower or removed lines aren't.
    pub fn widens(&self) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item.change, Change::Added | Change::Wider))
    }
}

/// One line of a [`Summary`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What it is, in plain words. Never a secret's value.
    pub text: String,
    /// How it compares with before.
    pub change: Change,
}

impl Item {
    fn new(text: String, change: Change) -> Self {
        Self { text, change }
    }
}

/// How a line compares with the agent before (or the defaults).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// New.
    Added,
    /// Lets the agent do more than before.
    Wider,
    /// Lets it do less.
    Narrower,
    /// The same.
    Unchanged,
    /// Gone.
    Removed,
}

/// A tool's own rule against the class's default (ask): allow is wider, deny narrower.
fn mcp_change(rule: Rule) -> Change {
    match rule {
        Rule::Allow => Change::Wider,
        Rule::Deny => Change::Narrower,
        Rule::Ask => Change::Unchanged,
    }
}

fn server_text(server: &ServerLaunch) -> String {
    let mut text = format!(
        "MCP server {}: runs {}",
        server.name,
        server.program.display()
    );
    if !server.args.is_empty() {
        text.push_str(&format!(" {}", server.args.join(" ")));
    }
    if !server.secrets.is_empty() {
        let vars: Vec<&str> = server.secrets.keys().map(String::as_str).collect();
        text.push_str(&format!(", given {} from the Keychain", vars.join(", ")));
    }
    text
}

/// The manifest's policy: the defaults, or the one profile it names, checked.
fn policy(
    section: Option<PolicyFile>,
    mut profiles: BTreeMap<String, toml::Table>,
) -> Result<Policy, ManifestError> {
    let Some(section) = section else {
        if let Some(extra) = profiles.keys().next() {
            return Err(ManifestError::Profile(format!(
                "it defines {:?} and [policy] doesn't name it",
                short(extra)
            )));
        }
        return Ok(Policy::new(Profile::default()));
    };
    let table = profiles.remove(&section.profile).ok_or_else(|| {
        ManifestError::Profile(format!(
            "[policy] names {:?}, which it doesn't define",
            short(&section.profile)
        ))
    })?;
    if let Some(extra) = profiles.keys().next() {
        return Err(ManifestError::Profile(format!(
            "it defines {:?} and [policy] doesn't name it",
            short(extra)
        )));
    }
    let text = toml::to_string(&table).map_err(|e| ManifestError::Profile(e.to_string()))?;
    let profile = Profile::from_toml(&text).map_err(|e| ManifestError::Profile(e.to_string()))?;
    for root in &profile.sandbox_roots {
        if !in_corral(root) {
            return Err(ManifestError::Folder(short(root)));
        }
    }
    let unique: BTreeSet<&String> = profile.sandbox_roots.iter().collect();
    if unique.len() != profile.sandbox_roots.len() {
        return Err(ManifestError::Profile("a folder is listed twice".into()));
    }
    Policy::checked(profile).map_err(|e| ManifestError::Profile(e.to_string()))
}

/// Whether `root` is a folder inside `~/Corral`: `~/Corral/` then plain names, no `.` or `..`.
fn in_corral(root: &str) -> bool {
    let Some(rest) = root.strip_prefix(CORRAL_HOME) else {
        return false;
    };
    let rest = rest.trim_end_matches('/');
    !rest.is_empty()
        && root.len() <= 1_024
        && rest.split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && !part.chars().any(char::is_control)
        })
}

/// `icon` if it's a picture file inside the manifest's folder.
fn checked_icon(icon: &str) -> Result<PathBuf, ManifestError> {
    let bad = || ManifestError::Icon(short(icon));
    if icon.is_empty()
        || icon.len() > 1_024
        || icon.starts_with('~')
        || icon.chars().any(char::is_control)
    {
        return Err(bad());
    }
    let path = Path::new(icon);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(bad());
    }
    let kind_ok = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ICON_KINDS.contains(&e.to_ascii_lowercase().as_str()));
    if !kind_ok {
        return Err(bad());
    }
    Ok(path.to_path_buf())
}

/// `usd` in micro-USD, if it's a cap: above zero and at most [`MAX_USD`].
fn micro_usd(usd: f64) -> Result<u64, ManifestError> {
    if !usd.is_finite() || usd <= 0.0 || usd > MAX_USD {
        return Err(ManifestError::Budget(format!(
            "a cap is more than $0 and at most ${MAX_USD:.0}"
        )));
    }
    // At most 10^10 micro-USD: exact in f64 and in u64.
    Ok((usd * 1_000_000.0).round() as u64)
}

/// `text` without control characters other than line breaks and tabs, trimmed.
fn cleaned(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// `text` for an error: printable, at most 64 characters.
fn short(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

fn word(rule: Rule) -> &'static str {
    match rule {
        Rule::Allow => "allow",
        Rule::Ask => "ask",
        Rule::Deny => "deny",
    }
}

/// The class's name in a profile, e.g. `write.local`.
fn class_name(class: ActionClass) -> &'static str {
    match class {
        ActionClass::ReadLocal => "read.local",
        ActionClass::ReadLocalOutside => "read.local.outside",
        ActionClass::WriteLocal => "write.local",
        ActionClass::DeleteLocal => "delete.local",
        ActionClass::ExecShell => "exec.shell",
        ActionClass::NetRead => "net.read",
        ActionClass::NetReadUnlisted => "net.read.unlisted",
        ActionClass::NetWrite => "net.write",
        ActionClass::CommsSend => "comms.send",
        ActionClass::MoneySpend => "money.spend",
        ActionClass::McpCall => "mcp.call",
        ActionClass::ProviderTools => "provider_tools",
        ActionClass::BudgetThreshold => "budget.threshold",
        ActionClass::Unknown => "unknown",
    }
}

fn dollars(micro: u64) -> String {
    format!("${}.{:02}", micro / 1_000_000, (micro % 1_000_000) / 10_000)
}

/// FZ-01's body (the fuzz target in `crates/corral-adapters/fuzz` and the stable
/// `tests/manifest_fuzz.rs`): reads `text` as a manifest and checks every promise the reader
/// makes, panicking when one breaks. Returns whether `text` was accepted.
///
/// For any text: reading doesn't panic and an error is short. For an accepted manifest: every
/// class under its ceiling and every MCP tool under `mcp.call`'s; folders inside `~/Corral`;
/// the icon a plain relative path; programs absolute and secrets Keychain item names; caps in
/// order; persona within bounds; the same text read again the same; and its summary against
/// itself all unchanged.
#[cfg(feature = "test-support")]
pub fn check_any(text: &str) -> bool {
    let manifest = match Manifest::from_toml(text) {
        Ok(manifest) => manifest,
        Err(e) => {
            let said = e.to_string();
            assert!(
                !said.is_empty() && said.len() <= 2_000,
                "error text: {said:?}"
            );
            return false;
        }
    };
    let ceilings = manifest.policy.ceilings();
    for class in CLASSES {
        assert!(
            manifest.policy.effective(class).rule <= ceilings.ceiling(class),
            "{class:?} above its ceiling"
        );
    }
    let mcp_ceiling = ceilings.ceiling(ActionClass::McpCall);
    for (tool, rule) in manifest.policy.profile().mcp_rules() {
        assert!(rule <= mcp_ceiling, "{tool} above mcp.call's ceiling");
    }
    for root in &manifest.policy.profile().sandbox_roots {
        assert!(in_corral(root), "folder {root:?}");
        assert!(!root.split('/').any(|p| p == ".."), "folder {root:?}");
    }
    if let Some(icon) = &manifest.icon {
        assert!(
            icon.components().all(|c| matches!(c, Component::Normal(_))),
            "icon {icon:?}"
        );
    }
    for server in &manifest.mcp_servers {
        assert!(server.program.is_absolute(), "program {:?}", server.program);
        for item in server.secrets.values() {
            assert!(
                !item.starts_with("keychain:") && !item.is_empty(),
                "secret item {item:?}"
            );
        }
    }
    if let (Some(run), Some(month)) = (manifest.per_run_micro_usd, manifest.monthly_micro_usd) {
        assert!(run <= month, "caps {run} > {month}");
    }
    assert!(manifest.persona.chars().count() <= MAX_PERSONA, "persona");
    assert!(
        !manifest
            .persona
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t')),
        "persona control characters"
    );
    match Manifest::from_toml(text) {
        Ok(again) => assert!(again == manifest, "read twice, read differently"),
        Err(e) => panic!("accepted, then refused: {e}"),
    }
    let summary = manifest.summary(Some(&manifest));
    assert!(
        summary.items.iter().all(|i| i.change == Change::Unchanged),
        "itself not unchanged: {:?}",
        summary.items
    );
    assert!(!summary.widens(), "wider than itself");
    let fresh = manifest.summary(None);
    assert!(!fresh.items.is_empty(), "an empty summary");
    true
}
