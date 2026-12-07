//! Resource limits on CLI agents, the commands they run and MCP servers (security model T14,
//! TP-ACP-20, TP-MCP-100;
//! security review 2026-12-03, open item 3). Each starts under limits on CPU time, open files,
//! file size and how many more processes it may start, so a runaway loop, a fork bomb or a file
//! that fills the disk is stopped by the system, whether or not Stop all reaches it first. Limits
//! pass from a process to everything it starts, and each is set as both the soft and the hard
//! limit, so nothing under it can raise it.
//!
//! The limits are set by `/bin/bash`'s `ulimit`, which then `exec`s the program through `env`
//! (dropping the variables bash adds, so the program gets exactly the environment it was given):
//! the program keeps the process (and the process group Corral stops), and Corral needs no
//! `unsafe` code. A limit
//! higher than the system's own hard limit is lowered to it. If a limit can't be set, the program
//! doesn't start.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// How much a process and everything it starts may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// CPU time per process, in seconds. Past it, the system ends the process (SIGXCPU).
    pub cpu_seconds: u64,
    /// Open files per process.
    pub open_files: u64,
    /// The largest file a process may write, in bytes. Past it, the write fails (SIGXFSZ).
    pub file_size_bytes: u64,
    /// How many more processes may run as the user than were running when it started: macOS and
    /// Linux count every process of the user, so the limit is set from today's count.
    pub more_processes: u64,
}

impl Limits {
    /// A CLI agent's, and the commands it runs: generous for real work, finite for a runaway.
    pub const AGENT: Self = Self {
        cpu_seconds: 4 * 60 * 60,
        open_files: 4096,
        file_size_bytes: 4 * 1024 * 1024 * 1024,
        more_processes: 512,
    };
}

/// The shell that sets the limits. `$1`..`$4` are the limits, the rest is the program and its
/// arguments. Each limit is capped at the system's hard limit; any failure stops it with 125.
const SET_LIMITS: &str = r#"set -o pipefail
cap() { h=$(ulimit -H"$1"); if [ "$h" = unlimited ] || [ "$2" -le "$h" ]; then echo "$2"; else echo "$h"; fi; }
running=$(/bin/ps -U "$(/usr/bin/id -u)" -o pid= | /usr/bin/wc -l) &&
t=$(cap t "$1") && n=$(cap n "$2") && f=$(cap f "$3") && u=$(cap u $((running + $4))) &&
ulimit -t "$t" && ulimit -n "$n" && ulimit -f "$f" && ulimit -u "$u" || {
  echo "corral: couldn't set the agent's resource limits" >&2
  exit 125
}
shift 4
exec /usr/bin/env -u SHLVL -u PWD -u OLDPWD -u _ "$@""#;

/// Where `program` is: itself when it names a path, otherwise the first match on `path` (the
/// `PATH` the program will get, or Corral's when it gets none). Checked before the limits wrap it, so a missing program fails as
/// plainly as it would unwrapped.
pub fn find(program: &Path, path: Option<&str>) -> std::io::Result<PathBuf> {
    let missing = || {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "No such file or directory (os error 2)",
        )
    };
    if program.components().count() > 1 || program.is_absolute() {
        return if program.is_file() {
            Ok(program.to_path_buf())
        } else {
            Err(missing())
        };
    }
    // With no PATH of its own, the program would have searched Corral's.
    let corral_path = std::env::var("PATH").ok();
    path.or(corral_path.as_deref())
        .into_iter()
        .flat_map(|p| p.split(':'))
        .filter(|dir| !dir.is_empty())
        .map(|dir| Path::new(dir).join(program))
        .find(|candidate| candidate.is_file())
        .ok_or_else(missing)
}

/// The program to start instead of `program args`, so it runs under `limits`.
pub fn limited<A: Into<OsString>>(
    program: &Path,
    args: impl IntoIterator<Item = A>,
    limits: &Limits,
) -> (PathBuf, Vec<OsString>) {
    let mut wrapped: Vec<OsString> = vec![
        "-c".into(),
        SET_LIMITS.into(),
        "corral-limits".into(),
        limits.cpu_seconds.to_string().into(),
        limits.open_files.to_string().into(),
        // bash counts file size in 1024-byte blocks.
        (limits.file_size_bytes / 1024).to_string().into(),
        limits.more_processes.to_string().into(),
        program.as_os_str().to_owned(),
    ];
    wrapped.extend(args.into_iter().map(Into::into));
    (PathBuf::from("/bin/bash"), wrapped)
}
