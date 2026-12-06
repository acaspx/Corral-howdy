//! The reaper (security model T26, TP-ACP-07; security review 2026-12-03). macOS has no
//! parent-death signal, so a CLI agent whose host is force-quit or crashes would keep running,
//! with everything it started, outside the gate. Each agent therefore starts with a reaper: a
//! small process in its own process group whose stdin is a pipe from Corral.
//!
//! - Corral stops the agent itself (Stop, a finished run, a dropped one): it kills the agent's
//!   group, then writes `done` to the reaper, which leaves without signalling anything.
//! - Corral dies: the kernel closes its end of the pipe, the reaper reads end-of-file, and takes
//!   down the agent's group: SIGTERM, then SIGKILL after [`GRACE`] if anything is left.
//!
//! The app is its own reaper: `main` hands `corral --reap <group>` to [`reap_if_asked`] before
//! starting anything else, so there's no second program to ship or sign.

use super::AcpError;
use super::process::signal_group;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The argument that makes the app run as a reaper: `corral --reap <group>`.
pub const REAP_FLAG: &str = "--reap";

/// How long a reaped group gets between SIGTERM and SIGKILL: as long as Stop gives it (EV-STOP).
pub const GRACE: Duration = Duration::from_secs(2);

/// What Corral writes when it has stopped the agent itself.
const DONE: &str = "done";

/// How to start a reaper: a program and the arguments before `--reap <group>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaper {
    program: PathBuf,
    args: Vec<String>,
}

impl Reaper {
    /// A reaper that is `program`, run as `program ARGS… --reap <group>`.
    pub fn new(program: PathBuf, args: Vec<String>) -> Self {
        Self { program, args }
    }

    /// The running executable as its own reaper: the app, whose `main` calls [`reap_if_asked`].
    ///
    /// # Errors
    /// The executable's path can't be found.
    pub fn this_executable() -> Result<Self, AcpError> {
        let program = std::env::current_exe()
            .map_err(|e| AcpError::Io(format!("couldn't find Corral's own program: {e}")))?;
        Ok(Self::new(program, Vec::new()))
    }

    /// Starts watching process group `group`, in a process group of its own so nothing aimed at
    /// Corral's group or the agent's reaches it. The returned stdin is the pipe it watches.
    pub(crate) fn watch(
        &self,
        group: u32,
    ) -> Result<(std::process::Child, std::process::ChildStdin), AcpError> {
        use std::os::unix::process::CommandExt;
        let mut child = std::process::Command::new(&self.program)
            .args(&self.args)
            .args([REAP_FLAG, &group.to_string()])
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| {
                AcpError::Io(format!(
                    "couldn't start the agent's reaper ({}): {e}",
                    self.program.display()
                ))
            })?;
        let Some(stdin) = child.stdin.take() else {
            return Err(AcpError::Io("the agent's reaper has no pipe".into()));
        };
        Ok((child, stdin))
    }
}

/// Tells a reaper Corral has stopped its agent, then lets it go. Its exit is collected on a
/// thread of its own, so nothing waits on it.
pub(crate) fn dismiss(mut child: std::process::Child, mut stdin: std::process::ChildStdin) {
    use std::io::Write;
    if let Err(e) = writeln!(stdin, "{DONE}") {
        eprintln!("corral: couldn't dismiss an agent's reaper: {e}");
    }
    drop(stdin);
    std::thread::spawn(move || {
        if let Err(e) = child.wait() {
            eprintln!("corral: couldn't collect an agent's reaper: {e}");
        }
    });
}

/// If `args` (the program's own, first included) ask for the reaper, runs it on stdin to the end
/// and returns its exit code: 0 when it's done, 2 for a group it won't touch (a missing or bad
/// number, or 0 and 1, which `kill` reads as "my group" and "everything"). `None` otherwise: the
/// app should start as itself.
pub fn reap_if_asked(args: impl IntoIterator<Item = String>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    if args.next().as_deref() != Some(REAP_FLAG) {
        return None;
    }
    let Some(group) = args
        .next()
        .and_then(|g| g.parse::<u32>().ok())
        .filter(|g| *g > 1)
    else {
        eprintln!("corral: {REAP_FLAG} needs the agent's process group");
        return Some(2);
    };
    run(group, std::io::stdin().lock(), GRACE);
    Some(0)
}

/// Watches `input` until Corral says it's done, or it closes. Closed means Corral is gone: the
/// group gets SIGTERM, then SIGKILL once it's empty or `grace` has passed.
pub fn run(group: u32, input: impl Read, grace: Duration) {
    let mut input = BufReader::new(input);
    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) if line.trim() == DONE => return,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // A pipe that can't be read can't say Corral is alive.
            Err(_) => break,
        }
    }
    signal_group(group, "TERM");
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline && group_alive(group) {
        std::thread::sleep(Duration::from_millis(50));
    }
    signal_group(group, "KILL");
}

/// Whether anything is left in process group `group` (`kill -0` to the group succeeds).
fn group_alive(group: u32) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", "--", &format!("-{group}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
