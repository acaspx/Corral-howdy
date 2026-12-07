//! A CLI agent's process (security model T14, T26; TP-ACP-04, 05). Each agent runs in its own
//! process group with a scrubbed environment: only the variables on [`PASSED_ON`], plus any the
//! user mapped for that agent, so a key in Corral's environment never reaches it. Stopping it
//! signals the whole group, so whatever the agent started stops too, and dropping an
//! [`AgentProcess`] kills the group, so a run whose future is dropped can't leave it running.
//! With a [`Reaper`], the group is also taken down if Corral itself dies (TP-ACP-07).

use super::AcpError;
use super::limits::{Limits, find, limited};
use super::reaper::{self, Reaper};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// The variables Corral passes on from its own environment: what a CLI needs to find its tools,
/// its home folder (and the agent's own sign-in there) and a locale. Nothing named after a key.
pub const PASSED_ON: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE", "TERM",
];

/// How much of the agent's stderr Corral keeps, from the end, for the trace when it fails.
pub const STDERR_KEPT: usize = 8 * 1024;

/// How to start an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    /// The program, by absolute path.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// The folder it works in.
    pub cwd: PathBuf,
    /// Variables the user mapped for this agent, on top of [`PASSED_ON`]. Shown in the agent's
    /// permission summary (system design §11).
    pub mapped: Vec<(String, String)>,
}

/// The environment `command` runs with: [`PASSED_ON`] taken from `parent`, then its mapped
/// variables.
pub fn scrubbed_env(
    command: &AgentCommand,
    parent: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = parent
        .into_iter()
        .filter(|(name, _)| PASSED_ON.contains(&name.as_str()))
        .collect();
    for (name, value) in &command.mapped {
        env.retain(|(kept, _)| kept != name);
        env.push((name.clone(), value.clone()));
    }
    env
}

/// A running agent.
pub struct AgentProcess {
    child: Child,
    group: Option<u32>,
    stderr: Arc<Mutex<Vec<u8>>>,
    /// The reaper watching the group, and the pipe it watches.
    reaper: Option<(std::process::Child, std::process::ChildStdin)>,
}

impl AgentProcess {
    /// Starts `command` in its own process group with `env` (from [`scrubbed_env`]), with no
    /// reaper. Returns the process and its stdout and stdin, for the ACP session.
    pub fn spawn(
        command: &AgentCommand,
        env: Vec<(String, String)>,
    ) -> Result<(Self, ChildStdout, ChildStdin), AcpError> {
        Self::spawn_with(command, env, None)
    }

    /// As [`AgentProcess::spawn`], and with `reaper` watching the group, so it's taken down if
    /// Corral dies. If the reaper can't start, the agent is stopped and doesn't run. The agent runs
    /// under [`Limits::AGENT`] (TP-ACP-20).
    pub fn spawn_with(
        command: &AgentCommand,
        env: Vec<(String, String)>,
        reaper: Option<&Reaper>,
    ) -> Result<(Self, ChildStdout, ChildStdin), AcpError> {
        Self::spawn_limited(command, env, reaper, &Limits::AGENT)
    }

    /// As [`AgentProcess::spawn_with`], under `limits`.
    pub fn spawn_limited(
        command: &AgentCommand,
        env: Vec<(String, String)>,
        reaper: Option<&Reaper>,
        limits: &Limits,
    ) -> Result<(Self, ChildStdout, ChildStdin), AcpError> {
        let path = env
            .iter()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.as_str());
        let found = find(&command.program, path).map_err(|e| {
            AcpError::Io(format!("couldn't start {}: {e}", command.program.display()))
        })?;
        let (program, args) = limited(&found, &command.args, limits);
        let mut child = Command::new(program)
            .args(args)
            .current_dir(&command.cwd)
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                AcpError::Io(format!("couldn't start {}: {e}", command.program.display()))
            })?;
        let group = child.id();
        let watcher = match (reaper, group) {
            (None, _) => None,
            (Some(reaper), Some(group)) => match reaper.watch(group) {
                Ok(watching) => Some(watching),
                Err(e) => {
                    signal_group(group, "KILL");
                    return Err(e);
                }
            },
            (Some(_), None) => {
                return Err(AcpError::Io(
                    "the agent ended before its reaper could watch it".into(),
                ));
            }
        };
        let (Some(stdout), Some(stdin)) = (child.stdout.take(), child.stdin.take()) else {
            if let Some(group) = group {
                signal_group(group, "KILL");
            }
            if let Some((watching, pipe)) = watcher {
                reaper::dismiss(watching, pipe);
            }
            return Err(AcpError::Io("the agent's pipes weren't set up".into()));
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

    /// The reaper's process ID, while one watches the agent.
    pub fn reaper_id(&self) -> Option<u32> {
        self.reaper.as_ref().map(|(child, _)| child.id())
    }

    /// The end of the agent's stderr, at most [`STDERR_KEPT`] bytes, with anything key-shaped
    /// redacted (T6, TP-SEC-04). Untrusted text.
    pub fn stderr_tail(&self) -> String {
        self.stderr
            .lock()
            .map(|kept| corral_core::redact::redact(&String::from_utf8_lossy(&kept)).into_owned())
            .unwrap_or_default()
    }

    /// Stops the agent and everything it started: SIGTERM to its process group, then SIGKILL
    /// after `grace` if it hasn't exited (EV-STOP: within 2 s), then SIGKILL to anything it left
    /// in the group. Afterwards the group is forgotten, so a reused number is never signalled.
    pub async fn stop(&mut self, grace: Duration) {
        self.signal("TERM");
        if tokio::time::timeout(grace, self.child.wait())
            .await
            .is_err()
        {
            self.signal("KILL");
            if let Err(e) = self.child.wait().await {
                eprintln!("corral: couldn't reap an ACP agent after SIGKILL: {e}");
            }
        }
        self.signal("KILL");
        self.group = None;
        self.dismiss_reaper();
    }

    /// The group is down: the reaper can go.
    fn dismiss_reaper(&mut self) {
        if let Some((child, pipe)) = self.reaper.take() {
            reaper::dismiss(child, pipe);
        }
    }

    fn signal(&self, signal: &str) {
        if let Some(group) = self.group {
            signal_group(group, signal);
        }
    }
}

impl Drop for AgentProcess {
    fn drop(&mut self) {
        // A run whose future was dropped (Stop's force-drop) must not leave anything running.
        // The leader hasn't been reaped, so its number still names this group.
        self.signal("KILL");
        self.dismiss_reaper();
    }
}

/// Sends `signal` to process group `group`. `kill -s SIG -- -PGID` signals the whole group (macOS
/// and Linux). An empty group makes `kill` fail, which is the outcome wanted, so only failing to
/// run it is reported.
pub(crate) fn signal_group(group: u32, signal: &str) {
    if let Err(e) = std::process::Command::new("/bin/kill")
        .args(["-s", signal, "--", &format!("-{group}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        eprintln!("corral: couldn't signal a process group: {e}");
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
