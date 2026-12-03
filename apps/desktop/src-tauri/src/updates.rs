//! Updates in the app (M8 item 2; decided 2026-12-03, docs/08-releasing.md, TP-UPD-08..10).
//!
//! Corral checks on launch and then looks every hour whether a day has passed since the last
//! check. The main window shows what it found and offers "Update to 0.2.0". The update installs
//! only when the user agrees and no agent is working; then Corral restarts. Beta updates are a
//! setting, kept in `updates.json` in Corral's folder. The feeds and channels are
//! `corral_update`'s. Tauri's updater downloads the archive and checks it against the public key
//! built into the app before installing anything. A build without that key never checks.

use corral_update::{Channel, UpdateSettings};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// The largest `updates.json` read.
const MAX_SETTINGS_BYTES: usize = 1_024;
/// How often the background task looks whether a check is due.
pub const LOOK_EVERY_SECS: u64 = 60 * 60;

/// An update a check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    /// Its version.
    pub version: String,
    /// What changed.
    pub notes: String,
}

/// What the main window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    /// The version running now.
    pub current: String,
    /// Whether this build updates itself (it has the update key built in).
    pub enabled: bool,
    /// Whether beta updates are on.
    pub beta: bool,
    /// What the last check found, if anything.
    pub available: Option<Found>,
    /// When a check last worked, in ms since the epoch.
    #[ts(type = "number | null")]
    pub checked_at_ms: Option<u64>,
    /// Why the last check failed, or the settings couldn't be read or saved.
    pub error: Option<String>,
    /// Agents working now.
    pub working: u32,
    /// Whether the update can install now: there is one, and no agent is working.
    pub can_install: bool,
}

#[derive(Debug, Default)]
struct State {
    settings: UpdateSettings,
    settings_error: Option<String>,
    available: Option<Found>,
    checked_at_ms: Option<u64>,
    check_error: Option<String>,
}

/// Agents working now, from the corral's supervisor.
pub type Working = Arc<dyn Fn() -> usize + Send + Sync>;

/// The app's updates.
pub struct Updates {
    path: PathBuf,
    current: String,
    enabled: bool,
    state: Mutex<State>,
    working: OnceLock<Working>,
}

fn load(path: &Path) -> Result<UpdateSettings, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(UpdateSettings::default()),
        Err(e) => return Err(format!("Couldn't read the update settings: {e}")),
    };
    if bytes.len() > MAX_SETTINGS_BYTES {
        return Err("The update settings file is too large to be Corral's.".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("The update settings are damaged: {e}"))
}

fn save(path: &Path, settings: UpdateSettings) -> Result<(), String> {
    let io = |e: std::io::Error| format!("Couldn't save the update settings: {e}");
    let bytes = serde_json::to_vec(&settings)
        .map_err(|e| format!("Couldn't save the update settings: {e}"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let mut temp = path.to_path_buf().into_os_string();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, &bytes).map_err(io)?;
    std::fs::rename(&temp, path).map_err(io)
}

impl Updates {
    /// Updates for the app at `current`, with settings at `path`. `enabled` is whether the build
    /// has the update key; without it nothing is checked or installed. Damaged settings mean
    /// stable updates, and say so.
    pub fn open(path: impl AsRef<Path>, current: &str, enabled: bool) -> Self {
        let path = path.as_ref().to_path_buf();
        let (settings, settings_error) = match load(&path) {
            Ok(settings) => (settings, None),
            Err(e) => (UpdateSettings::default(), Some(e)),
        };
        Self {
            path,
            current: current.to_owned(),
            enabled,
            state: Mutex::new(State {
                settings,
                settings_error,
                ..State::default()
            }),
            working: OnceLock::new(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        // A panic while holding it leaves plain data behind; carry on with it.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Lets updates see how many agents are working. The first one attached stays.
    pub fn attach(&self, working: Working) {
        if self.working.set(working).is_err() {
            eprintln!("corral: updates already see the corral");
        }
    }

    fn working_now(&self) -> usize {
        // Before the corral opens, nothing runs.
        self.working.get().map_or(0, |count| count())
    }

    /// The channel the settings follow.
    pub fn channel(&self) -> Channel {
        self.state().settings.channel()
    }

    /// Whether a check is due at `now_ms`: on launch, a day after the last check that worked,
    /// or after one that failed. Never in a build without the update key.
    pub fn due(&self, now_ms: u64) -> bool {
        if !self.enabled {
            return false;
        }
        let state = self.state();
        if state.check_error.is_some() {
            // The last check failed: try again on the next hourly look.
            return true;
        }
        corral_update::due(state.checked_at_ms, now_ms)
    }

    /// Records a check made at `at_ms`: what it found, or why it failed. A failure keeps what
    /// the last check found.
    pub fn checked(&self, at_ms: u64, result: Result<Option<Found>, String>) {
        let mut state = self.state();
        match result {
            Ok(found) => {
                state.available = found;
                state.checked_at_ms = Some(at_ms);
                state.check_error = None;
            }
            Err(e) => state.check_error = Some(e),
        }
    }

    /// Turns beta updates on or off and saves it. Returns the setting now.
    pub fn set_beta(&self, on: bool) -> Result<bool, String> {
        let settings = UpdateSettings { beta: on };
        save(&self.path, settings)?;
        let mut state = self.state();
        state.settings = settings;
        state.settings_error = None;
        // What the other channel offered no longer applies.
        state.available = None;
        state.checked_at_ms = None;
        Ok(on)
    }

    /// Whether the update can install now: the build updates itself, there is one, and no
    /// agent is working (TP-UPD-09).
    pub fn may_install(&self) -> Result<(), String> {
        if !self.enabled {
            return Err("This build of Corral doesn't update itself.".into());
        }
        if self.state().available.is_none() {
            return Err("There's no update to install.".into());
        }
        let working = self.working_now();
        if corral_update::may_restart(working) {
            Ok(())
        } else {
            Err(format!(
                "Corral restarts to update once no agent is working. {working} {} working now.",
                if working == 1 { "is" } else { "are" }
            ))
        }
    }

    /// What the main window shows.
    pub fn view(&self) -> UpdateView {
        let working = self.working_now();
        let state = self.state();
        UpdateView {
            current: self.current.clone(),
            enabled: self.enabled,
            beta: state.settings.beta,
            available: state.available.clone(),
            checked_at_ms: state.checked_at_ms,
            error: state
                .check_error
                .clone()
                .or_else(|| state.settings_error.clone()),
            working: u32::try_from(working).unwrap_or(u32::MAX),
            can_install: self.enabled
                && state.available.is_some()
                && corral_update::may_restart(working),
        }
    }
}

/// Whether this build has the update key built in (`plugins.updater.pubkey` in tauri.conf.json).
pub fn key_built_in(config: &tauri::Config) -> bool {
    config
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater.get("pubkey"))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|key| !key.trim().is_empty())
}

/// Checks the feed for the settings' channel: GitHub, then the website.
async fn check_feed<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    updates: &Updates,
) -> Result<Option<tauri_plugin_updater::Update>, String> {
    use tauri_plugin_updater::UpdaterExt;
    let endpoints = updates
        .channel()
        .endpoints()
        .iter()
        .map(|url| tauri::Url::parse(url).map_err(|e| format!("{url}: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    app.updater_builder()
        .endpoints(endpoints)
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| format!("Couldn't check for updates: {e}"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Checks now and records what it found.
pub async fn check_now<R: tauri::Runtime>(app: &tauri::AppHandle<R>, updates: &Updates) {
    if !updates.enabled {
        return;
    }
    let found = check_feed(app, updates).await.map(|update| {
        update.map(|u| Found {
            version: u.version,
            notes: u.body.unwrap_or_default(),
        })
    });
    updates.checked(now_ms(), found);
}

/// Checks on launch, then looks every hour whether a check is due. Lives as long as the app.
pub fn start_checking<R: tauri::Runtime>(app: tauri::AppHandle<R>, updates: Arc<Updates>) {
    if !updates.enabled {
        return;
    }
    tauri::async_runtime::spawn(async move {
        loop {
            if updates.due(now_ms()) {
                check_now(&app, &updates).await;
            }
            tokio::time::sleep(std::time::Duration::from_secs(LOOK_EVERY_SECS)).await;
        }
    });
}

/// Command: what the main window shows.
#[tauri::command(async)]
pub fn update_status(updates: tauri::State<'_, Arc<Updates>>) -> UpdateView {
    updates.view()
}

/// Command: check now.
#[tauri::command]
pub async fn check_for_updates<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    updates: tauri::State<'_, Arc<Updates>>,
) -> Result<UpdateView, String> {
    check_now(&app, &updates).await;
    Ok(updates.view())
}

/// Command: turn beta updates on or off, then check that channel.
#[tauri::command]
pub async fn set_beta_updates<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    updates: tauri::State<'_, Arc<Updates>>,
    on: bool,
) -> Result<UpdateView, String> {
    updates.set_beta(on)?;
    check_now(&app, &updates).await;
    Ok(updates.view())
}

/// Command: install the update and restart, only if no agent is working (TP-UPD-09). The
/// archive is fetched again and checked against the built-in key before anything is replaced.
#[tauri::command]
pub async fn install_update<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    updates: tauri::State<'_, Arc<Updates>>,
) -> Result<(), String> {
    updates.may_install()?;
    let wanted = updates.view().available.map(|f| f.version);
    let Some(update) = check_feed(&app, &updates).await? else {
        return Err("The update is no longer offered.".into());
    };
    if Some(&update.version) != wanted.as_ref() {
        updates.checked(
            now_ms(),
            Ok(Some(Found {
                version: update.version.clone(),
                notes: update.body.clone().unwrap_or_default(),
            })),
        );
        return Err(format!(
            "A newer update, {}, is out. Check it, then update.",
            update.version
        ));
    }
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("The update didn't install: {e}"))?;
    if updates.may_install().is_err() {
        return Err(
            "The update is installed. An agent started while it downloaded, so it runs \
                    the next time Corral opens."
                .into(),
        );
    }
    app.restart()
}
