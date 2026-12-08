//! Guards on the programs Corral starts: CLI agents, the commands they run, and MCP servers
//! (security model T14, T26). Each runs in a process group of its own, under resource [`Limits`],
//! with a [`Reaper`] taking the group down if Corral dies.

mod limits;
mod reaper;

pub use limits::{Limits, find, limited};
pub use reaper::{GRACE, REAP_FLAG, Reaper, dismiss, reap_if_asked, run};

use std::process::Stdio;

/// Sends `signal` to process group `group` with `kill -s SIG -- -PGID`. An empty group makes
/// `kill` fail, which is the outcome wanted, so only failing to run it is reported.
pub fn signal_group(group: u32, signal: &str) {
    if let Err(e) = std::process::Command::new("/bin/kill")
        .args(["-s", signal, "--", &format!("-{group}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        eprintln!("corral: couldn't signal a process group: {e}");
    }
}
