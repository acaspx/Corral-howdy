//! Adding Claude Code (M5; ADR-017, TP-ACP-16, TP-MAN-04). The user installs Anthropic's ACP
//! adapter with npm and adds it here. Corral keeps the path as installed and the SHA-256 of the
//! file it resolves to, in `claude-code.json` in its own folder, written whole or not at all, and
//! runs only that file (`corral_adapters::acp::ClaudeCode`). A file that can't be read means
//! nothing is added. Claude Code runs on the Anthropic key, never a Claude plan, in its own folder
//! `~/Corral/Claude Code` and with a config folder of Corral's.

use crate::agent_policies::AgentPolicies;
use crate::agent_tools::{agent_folder, permission_tools_under};
use crate::keys::{Keys, corral_follows_keys};
use corral_adapters::acp::{AcpDriver, ClaudeCode, Reaper, sha256_file};
use corral_adapters::catalog::CliAgent;
use corral_core::event::{EventBody, FailureReason, RunFailed};
use corral_core::supervisor::{CancelToken, EventSink, RunDriver, RunFuture, RunRequest};
use corral_secrets::{Provider, SecretStore};
use corral_tools::CheckpointDesk;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::{AppHandle, Manager, State};

/// The adapter's command, as npm installs it.
pub const ADAPTER: &str = "claude-agent-acp";

/// How to install it.
pub const INSTALL: &str = "npm install -g @agentclientprotocol/claude-agent-acp";

/// The agent's name, and its folder's under `~/Corral`.
pub const NAME: &str = "Claude Code";

/// What Corral can't see or stop for Claude Code, shown before it's added (ADR-017, T22, T32).
pub const GAPS: [&str; 5] = [
    "Claude Code reads, searches and lists your files without asking.",
    "An edit or command you approve is carried out by Claude Code itself, not in Corral's sandbox or terminal.",
    "Its web searches and fetches are made by Claude Code itself.",
    "A project's own .claude settings can pre-approve some of its tools.",
    "Corral stops a task once what Claude Code reports it has spent crosses a cap. It reports as it works, so a task can go a little past a cap first. Keep a spend limit on your Anthropic key in the Claude Console.",
];

/// The largest setup file read. The real one is a few hundred bytes.
pub const MAX_SETUP_BYTES: usize = 4 * 1024;

/// The adapter the user added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    /// Its path as installed (usually npm's `bin` link), by absolute path.
    pub program: PathBuf,
    /// The SHA-256 of the file that path resolves to, lowercase hex.
    pub sha256: String,
}

/// Whether Claude Code is added, kept in Corral's folder.
pub struct ClaudeCodeSetup {
    path: PathBuf,
    added: Mutex<Option<Added>>,
    problem: Option<String>,
}

impl ClaudeCodeSetup {
    /// The setup saved at `path`. Nothing is added if there's no file, or one that can't be
    /// read; then [`Self::problem`] says why.
    pub fn open(path: PathBuf) -> Self {
        let (added, problem) = match read(&path) {
            Ok(added) => (added, None),
            Err(problem) => (None, Some(problem)),
        };
        Self {
            path,
            added: Mutex::new(added),
            problem,
        }
    }

    /// Why the saved setup couldn't be read, if it couldn't.
    pub fn problem(&self) -> Option<String> {
        self.problem.clone()
    }

    /// The adapter added, if any.
    pub fn added(&self) -> Option<Added> {
        self.lock().clone()
    }

    /// Adds the adapter at `program`: an absolute path to a file. Keeps the path and the SHA-256
    /// of the file it resolves to, and saves them.
    pub fn add(&self, program: &Path) -> Result<Added, String> {
        if !program.is_absolute() {
            return Err(format!(
                "{} isn't a full path to the adapter.",
                program.display()
            ));
        }
        let resolved = std::fs::canonicalize(program)
            .map_err(|e| format!("Corral can't find {}: {e}", program.display()))?;
        if !resolved.is_file() {
            return Err(format!("{} isn't a file.", program.display()));
        }
        let sha256 = sha256_file(&resolved)
            .map_err(|e| format!("Corral couldn't read {}: {e}", resolved.display()))?;
        let added = Added {
            program: program.to_path_buf(),
            sha256,
        };
        write(&self.path, Some(&added))?;
        *self.lock() = Some(added.clone());
        Ok(added)
    }

    /// Forgets the adapter.
    pub fn remove(&self) -> Result<(), String> {
        write(&self.path, None)?;
        *self.lock() = None;
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Added>> {
        self.added.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn read(path: &Path) -> Result<Option<Added>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Claude Code's setup couldn't be read: {e}")),
    };
    if bytes.len() > MAX_SETUP_BYTES {
        return Err(format!(
            "Claude Code's setup is {} bytes; the most is 4 KB",
            bytes.len()
        ));
    }
    serde_json::from_slice::<Option<Added>>(&bytes)
        .map_err(|e| format!("Claude Code's setup couldn't be read: {e}"))
}

/// Saves `added`, or nothing: a temp file next to it, then a rename.
fn write(path: &Path, added: Option<&Added>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Claude Code's setup couldn't be saved: {e}");
    let bytes = serde_json::to_vec_pretty(&added)
        .map_err(|e| format!("Claude Code's setup couldn't be saved: {e}"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, &bytes).map_err(fail)?;
    std::fs::rename(&temp, path).map_err(fail)
}

/// The adapter in each of `dirs` that has one, once each, in order.
pub fn found_in(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        let candidate = dir.join(ADAPTER);
        if candidate.is_file() && !found.contains(&candidate) {
            found.push(candidate);
        }
    }
    found
}

/// The folders npm usually puts global commands in: Homebrew's, the system's, and the common
/// per-user ones, newest nvm Node first.
pub fn usual_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".npm-global/bin"),
        home.join(".local/bin"),
        home.join(".volta/bin"),
        home.join(".bun/bin"),
    ];
    if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        let mut versions: Vec<PathBuf> = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => versions.push(entry.path().join("bin")),
                Err(e) => eprintln!("corral: couldn't list a Node version under ~/.nvm: {e}"),
            }
        }
        versions.sort();
        versions.reverse();
        dirs.extend(versions);
    }
    dirs
}

/// How Corral launches the `added` adapter for a user with home `home`, Corral's folder `data`.
pub fn launch(added: &Added, home: &Path, data: &Path) -> ClaudeCode {
    ClaudeCode {
        program: added.program.clone(),
        sha256: added.sha256.clone(),
        cwd: agent_folder(home, NAME),
        config_dir: data.join("claude-code").join("config"),
    }
}

/// The folder the adapter was installed in, put first on its `PATH` so it finds the Node beside
/// it.
pub fn bin_dir(added: &Added) -> Option<PathBuf> {
    added.program.parent().map(Path::to_path_buf)
}

/// Claude Code's runs: each one starts the adapter added at the time, under its saved policy,
/// so adding, removing or a policy save applies from the next run. Without an adapter added, or
/// with a policy that can't be used, the run fails saying why (it fails closed).
pub struct ClaudeCodeRuns {
    setup: Arc<ClaudeCodeSetup>,
    keys: Arc<dyn SecretStore>,
    policies: AgentPolicies,
    desk: Arc<CheckpointDesk>,
    home: PathBuf,
    data: PathBuf,
}

impl ClaudeCodeRuns {
    /// Runs on the `keys` Anthropic key, with permission requests decided under `policies` on
    /// `desk`, for a user with home `home` and Corral's folder `data`.
    pub fn new(
        setup: Arc<ClaudeCodeSetup>,
        keys: Arc<dyn SecretStore>,
        policies: AgentPolicies,
        desk: Arc<CheckpointDesk>,
        home: PathBuf,
        data: PathBuf,
    ) -> Self {
        Self {
            setup,
            keys,
            policies,
            desk,
            home,
            data,
        }
    }

    /// The driver for the next run, or why there's none.
    pub fn driver(&self) -> Result<AcpDriver, String> {
        let added = self
            .setup
            .added()
            .ok_or("Claude Code isn't added. Add it in Settings, then try again.")?;
        let agent = CliAgent::ClaudeCode.agent_card().id;
        let policy = self
            .policies
            .load(&agent)
            .map_err(|e| format!("Claude Code's policy can't be used, so it didn't start: {e}"))?;
        let launch = launch(&added, &self.home, &self.data);
        let tools = permission_tools_under(&launch.cwd, Arc::clone(&self.desk), policy)?;
        // The app is its own reaper: if Corral is force-quit or crashes, the agent and
        // everything it started are taken down (T26, TP-ACP-07). Without one, it doesn't start.
        let reaper = Reaper::this_executable()
            .map_err(|e| format!("Claude Code didn't start, because nothing could stop it if Corral quit unexpectedly: {e}"))?;
        let mut driver = launch
            .driver(Arc::clone(&self.keys))
            .with_tools(tools)
            .with_reaper(reaper);
        if let Some(dir) = bin_dir(&added) {
            driver = driver.with_path_prefix(&dir);
        }
        Ok(driver)
    }
}

impl RunDriver for ClaudeCodeRuns {
    fn run(&self, request: RunRequest, sink: EventSink, cancel: CancelToken) -> RunFuture {
        match self.driver() {
            Ok(driver) => driver.run(request, sink, cancel),
            Err(message) => Box::pin(async move {
                if let Err(e) = sink.emit(EventBody::RunFailed(RunFailed {
                    reason: FailureReason::Adapter,
                    message,
                })) {
                    eprintln!("corral: couldn't record why Claude Code didn't start: {e}");
                }
            }),
        }
    }
}

/// The adapter added, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeCodeAdded {
    /// Its path as installed.
    pub program: String,
    /// Its SHA-256, lowercase hex.
    pub sha256: String,
}

/// What the window's Claude Code section shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeCodeStatus {
    /// The adapter added, if any.
    pub added: Option<ClaudeCodeAdded>,
    /// Adapters found where npm puts them, to offer.
    pub found: Vec<String>,
    /// Whether the Anthropic key it runs on is connected.
    pub key_connected: bool,
    /// How to install the adapter.
    pub install: String,
    /// What Corral can't see or stop for it.
    pub gaps: Vec<String>,
    /// Why the saved setup couldn't be read, if it couldn't.
    pub problem: Option<String>,
}

/// The status of `setup`, with the adapters `found` and whether the key is connected.
pub fn status(setup: &ClaudeCodeSetup, found: &[PathBuf], key_connected: bool) -> ClaudeCodeStatus {
    ClaudeCodeStatus {
        added: setup.added().map(|added| ClaudeCodeAdded {
            program: added.program.to_string_lossy().into_owned(),
            sha256: added.sha256,
        }),
        found: found
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        key_connected,
        install: INSTALL.to_owned(),
        gaps: GAPS.map(str::to_owned).to_vec(),
        problem: setup.problem(),
    }
}

fn current(app: &AppHandle, setup: &ClaudeCodeSetup, keys: &dyn SecretStore) -> ClaudeCodeStatus {
    let found = match app.path().home_dir() {
        Ok(home) => found_in(&usual_dirs(&home)),
        Err(e) => {
            eprintln!("corral: no home folder, so Claude Code's adapter isn't looked for: {e}");
            Vec::new()
        }
    };
    let key_connected = match keys.get(Provider::Anthropic) {
        Ok(key) => key.is_some(),
        Err(e) => {
            eprintln!("corral: couldn't check the Anthropic key: {e}");
            false
        }
    };
    status(setup, &found, key_connected)
}

/// Command: whether Claude Code is added, and what adding it means.
#[tauri::command(async)]
pub fn claude_code_status(
    app: AppHandle,
    setup: State<'_, Arc<ClaudeCodeSetup>>,
    keys: State<'_, Keys>,
) -> ClaudeCodeStatus {
    current(&app, &setup, keys.0.as_ref())
}

/// Command: adds the adapter at `program`. Claude Code joins the corral when the Anthropic key is
/// connected.
#[tauri::command(async)]
pub fn add_claude_code(
    app: AppHandle,
    setup: State<'_, Arc<ClaudeCodeSetup>>,
    keys: State<'_, Keys>,
    program: String,
) -> Result<ClaudeCodeStatus, String> {
    setup.add(Path::new(&program))?;
    corral_follows_keys(&app, keys.0.as_ref());
    Ok(current(&app, &setup, keys.0.as_ref()))
}

/// Command: forgets the adapter. Claude Code leaves the corral.
#[tauri::command(async)]
pub fn remove_claude_code(
    app: AppHandle,
    setup: State<'_, Arc<ClaudeCodeSetup>>,
    keys: State<'_, Keys>,
) -> Result<ClaudeCodeStatus, String> {
    setup.remove()?;
    corral_follows_keys(&app, keys.0.as_ref());
    Ok(current(&app, &setup, keys.0.as_ref()))
}
