//! An MCP server's process (security model T14, T23, T29; TP-MCP-17, TP-MAN-04, 05). A server
//! is a program with the user's rights, so Corral runs only the one the user added: by absolute
//! path, and only while its SHA-256 is the one recorded. It runs in its own process group with a
//! scrubbed environment: [`PASSED_ON`] from Corral's, then the secrets named for that server
//! (read from the Keychain by the caller, at launch). Stopping it signals the whole group, and
//! dropping an [`McpProcess`] kills it. Like a CLI agent, it runs under [`Limits::AGENT`], and
//! with a [`Reaper`] it's taken down if Corral dies (TP-MCP-100..102).

use super::McpError;
use crate::child::{self, Limits, Reaper, limited, signal_group};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// The variables Corral passes on from its own environment: what a program needs to find its
/// tools, its home folder and a locale. Nothing named after a key.
pub const PASSED_ON: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE",
];

/// How much of a server's stderr Corral keeps, from the end, for the trace when it fails.
pub const STDERR_KEPT: usize = 8 * 1024;

/// How to start an MCP server.
#[derive(Clone, PartialEq, Eq)]
pub struct McpCommand {
    /// The program, by absolute path.
    pub program: PathBuf,
    /// Its SHA-256 when the user added it, lowercase hex. A changed program doesn't start.
    pub sha256: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// The secrets named for it, read from the Keychain at launch: variable name and value.
    /// Their values are never printed.
    pub secrets: Vec<(String, String)>,
}

impl fmt::Debug for McpCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.secrets.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("McpCommand")
            .field("program", &self.program)
            .field("sha256", &self.sha256)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .field("secrets", &names)
            .finish()
    }
}

/// The environment `command` runs with: [`PASSED_ON`] from `parent`, then its secrets, which win
/// over a variable of the same name.
pub fn scrubbed_env(
    command: &McpCommand,
    parent: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = parent
        .into_iter()
        .filter(|(name, _)| PASSED_ON.contains(&name.as_str()))
        .collect();
    for (name, value) in &command.secrets {
        env.retain(|(kept, _)| kept != name);
        env.push((name.clone(), value.clone()));
    }
    env
}

/// The SHA-256 of the file at `path`, lowercase hex, read in pieces.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        hasher.update(chunk.get(..n).unwrap_or(&[]));
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// A running MCP server.
pub struct McpProcess {
    child: Child,
    group: Option<u32>,
    stderr: Arc<Mutex<Vec<u8>>>,
    /// The reaper watching the group, and the pipe it watches.
    reaper: Option<(std::process::Child, std::process::ChildStdin)>,
}

impl McpProcess {
    /// Starts `command` with [`scrubbed_env`] of `parent`, if its program is named by absolute
    /// path and still has the recorded SHA-256, under [`Limits::AGENT`] and with no reaper.
    /// Returns the process and its stdout and stdin, for [`super::McpClient::connect`].
    pub fn spawn(
        command: &McpCommand,
        parent: impl IntoIterator<Item = (String, String)>,
    ) -> Result<(Self, ChildStdout, ChildStdin), McpError> {
        Self::spawn_with(command, parent, None)
    }

    /// As [`McpProcess::spawn`], with `reaper` watching the server's group, so it's taken down
    /// if Corral dies. If the reaper can't start, the server is stopped and doesn't run.
    pub fn spawn_with(
        command: &McpCommand,
        parent: impl IntoIterator<Item = (String, String)>,
        reaper: Option<&Reaper>,
    ) -> Result<(Self, ChildStdout, ChildStdin), McpError> {
        let shown = command.program.display().to_string();
        if !command.program.is_absolute() {
            return Err(McpError::Launch(format!("{shown} isn't an absolute path")));
        }
        let found = sha256_file(&command.program)
            .map_err(|e| McpError::Launch(format!("couldn't read {shown}: {e}")))?;
        if !found.eq_ignore_ascii_case(&command.sha256) {
            return Err(McpError::Changed(shown));
        }
        // The checked program, under the same limits as a CLI agent (TP-MCP-100).
        let (program, args) = limited(&command.program, &command.args, &Limits::AGENT);
        let mut child = Command::new(program)
            .args(args)
            .current_dir(&command.cwd)
            .env_clear()
            .envs(scrubbed_env(command, parent))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| McpError::Launch(format!("couldn't start {shown}: {e}")))?;
        let group = child.id();
        let watcher = match (reaper, group) {
            (None, _) => None,
            (Some(reaper), Some(group)) => match reaper.watch(group) {
                Ok(watching) => Some(watching),
                Err(e) => {
                    signal_group(group, "KILL");
                    return Err(McpError::Launch(format!("{shown} didn't start: {e}")));
                }
            },
            (Some(_), None) => {
                return Err(McpError::Launch(format!(
                    "{shown} ended before its reaper could watch it"
                )));
            }
        };
        let (Some(stdout), Some(stdin)) = (child.stdout.take(), child.stdin.take()) else {
            if let Some(group) = group {
                signal_group(group, "KILL");
            }
            if let Some((watching, pipe)) = watcher {
                child::dismiss(watching, pipe);
            }
            return Err(McpError::Launch("the server's pipes weren't set up".into()));
        };
        let stderr = Arc::new(Mutex::new(Vec::new()));
        if let Some(err) = child.stderr.take() {
            tokio::spawn(keep_tail(err, stderr.clone()));
        }
        Ok((
            Self {
                child,
                group,
                stderr,
                reaper: watcher,
            },
            stdout,
            stdin,
        ))
    }

    /// The reaper's process ID, while one watches the server.
    pub fn reaper_id(&self) -> Option<u32> {
        self.reaper.as_ref().map(|(child, _)| child.id())
    }

    /// The end of the server's stderr, at most [`STDERR_KEPT`] bytes, with anything key-shaped
    /// redacted. Untrusted text.
    pub fn stderr_tail(&self) -> String {
        match self.stderr.lock() {
            // Anything key-shaped is redacted (T6, TP-SEC-04).
            Ok(kept) => corral_core::redact::redact(&String::from_utf8_lossy(&kept)).into_owned(),
            Err(_) => String::new(),
        }
    }

    /// Stops the server and everything it started: SIGTERM to its process group, then SIGKILL
    /// after `grace`, then SIGKILL to anything left in the group. Then the group is forgotten,
    /// so a reused number is never signalled.
    pub async fn stop(&mut self, grace: Duration) {
        self.signal("TERM");
        if tokio::time::timeout(grace, self.child.wait())
            .await
            .is_err()
        {
            self.signal("KILL");
            if let Err(e) = self.child.wait().await {
                eprintln!("corral: couldn't reap an MCP server after SIGKILL: {e}");
            }
        }
        self.signal("KILL");
        self.group = None;
        self.dismiss_reaper();
    }

    /// The group is down: the reaper can go.
    fn dismiss_reaper(&mut self) {
        if let Some((watching, pipe)) = self.reaper.take() {
            child::dismiss(watching, pipe);
        }
    }

    fn signal(&self, signal: &str) {
        if let Some(group) = self.group {
            signal_group(group, signal);
        }
    }
}

impl Drop for McpProcess {
    fn drop(&mut self) {
        // A run whose future was dropped must not leave a server running.
        self.signal("KILL");
        self.dismiss_reaper();
    }
}

async fn keep_tail(err: tokio::process::ChildStderr, kept: Arc<Mutex<Vec<u8>>>) {
    let mut err = BufReader::new(err);
    let mut chunk = [0_u8; 4096];
    loop {
        match err.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                let Ok(mut kept) = kept.lock() else { return };
                kept.extend_from_slice(chunk.get(..n).unwrap_or(&[]));
                let over = kept.len().saturating_sub(STDERR_KEPT);
                kept.drain(..over);
            }
        }
    }
}
