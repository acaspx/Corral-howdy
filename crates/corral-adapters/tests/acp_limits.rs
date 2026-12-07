//! TP-ACP-20: resource limits on CLI agents and the commands they run (security model T14;
//! security review 2026-12-03, open item 3). An agent, and everything it starts, runs under
//! limits on CPU time, open files, file size and how many more processes it may start, so a
//! runaway loop, a fork bomb or a file that fills the disk is stopped by the system before it can
//! take the Mac down, whether or not Stop all reaches it first. Limits pass from a process to
//! everything it starts, and nothing under them can raise them.
#![cfg(unix)]

use corral_adapters::acp::{AgentCommand, AgentProcess, Limits};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::io::AsyncReadExt;

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corral-limits-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir); // A leftover from an earlier run, if any.
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

fn bash(dir: &Path, script: &str) -> AgentCommand {
    AgentCommand {
        program: PathBuf::from("/bin/bash"),
        args: vec!["-c".into(), script.into()],
        cwd: dir.to_path_buf(),
        mapped: Vec::new(),
    }
}

/// Runs `script` under `limits` and returns what it printed, once it has ended.
async fn run(script: &str, limits: &Limits, within: Duration) -> String {
    let dir = scratch("run");
    let env = vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())];
    let (mut process, mut stdout, _stdin) =
        AgentProcess::spawn_limited(&bash(&dir, script), env, None, limits).expect("spawn");
    let mut said = String::new();
    let read = tokio::time::timeout(within, stdout.read_to_string(&mut said)).await;
    process.stop(Duration::from_millis(200)).await;
    let _ = std::fs::remove_dir_all(&dir); // Best effort.
    assert!(
        read.is_ok(),
        "still running after {within:?}; said {said:?}"
    );
    said
}

const SMALL: Limits = Limits {
    cpu_seconds: 1,
    open_files: 64,
    file_size_bytes: 1024 * 1024,
    more_processes: 20,
};

#[tokio::test]
async fn tp_acp_20_an_agent_runs_under_its_limits_and_can_t_raise_them() {
    let said = run(
        "ulimit -t; ulimit -n; ulimit -f; ulimit -Ht; ulimit -Hn; ulimit -Hf; ulimit -t 100 2>/dev/null && echo raised || echo kept",
        &SMALL,
        Duration::from_secs(10),
    )
    .await;
    let lines: Vec<&str> = said.lines().collect();
    // bash counts file size in 1024-byte blocks.
    assert_eq!(
        lines,
        ["1", "64", "1024", "1", "64", "1024", "kept"],
        "{said}"
    );
}

#[tokio::test]
async fn tp_acp_20_an_agent_may_start_only_so_many_more_processes() {
    let said = run(
        "ulimit -u; ps -U \"$(id -u)\" -o pid= | wc -l",
        &SMALL,
        Duration::from_secs(10),
    )
    .await;
    let mut lines = said
        .lines()
        .map(|l| l.trim().parse::<u64>().expect("a number"));
    let (allowed, running) = (lines.next().expect("limit"), lines.next().expect("count"));
    // A few more of ours may have started or ended between the count and the limit.
    assert!(
        allowed <= running + SMALL.more_processes + 10,
        "{allowed} for {running} running"
    );
    assert!(allowed >= SMALL.more_processes, "{allowed}");
}

#[tokio::test]
async fn tp_acp_20_a_runaway_loop_is_stopped_by_its_cpu_limit() {
    let said = run("while :; do :; done", &SMALL, Duration::from_secs(15)).await;
    assert_eq!(said, "", "the loop ended without a word");
}

#[tokio::test]
async fn tp_acp_20_a_file_can_t_grow_past_its_limit() {
    let said = run(
        "dd if=/dev/zero of=big bs=1024 count=4096 2>/dev/null; wc -c < big",
        &SMALL,
        Duration::from_secs(10),
    )
    .await;
    let size: u64 = said.trim().parse().expect("a size");
    assert!(size <= SMALL.file_size_bytes, "{size} bytes written");
}

#[test]
fn tp_acp_20_the_agent_limits_are_generous_but_finite() {
    let l = Limits::AGENT;
    assert_eq!(l.cpu_seconds, 4 * 60 * 60);
    assert_eq!(l.open_files, 4096);
    assert_eq!(l.file_size_bytes, 4 * 1024 * 1024 * 1024);
    assert_eq!(l.more_processes, 512);
}
