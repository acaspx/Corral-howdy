//! TP-MCP-100..102: an MCP server Corral starts has the guards a CLI agent has (security model
//! T14, T26). It runs under the same resource limits (TP-ACP-20), and a reaper watches it, so it
//! and everything it started are taken down if Corral is force-quit or crashes (TP-ACP-07). Stop
//! and dropping it dismiss the reaper; a server whose reaper can't start doesn't run.
#![cfg(unix)]

use corral_tools::child::{Limits, Reaper};
use corral_tools::mcp::{McpCommand, McpError, McpProcess, sha256_file};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

const BASH: &str = "/bin/bash";

fn bash(script: &str) -> McpCommand {
    McpCommand {
        program: PathBuf::from(BASH),
        sha256: sha256_file(&PathBuf::from(BASH)).expect("hash"),
        args: vec!["-c".into(), script.into()],
        cwd: std::env::temp_dir(),
        secrets: Vec::new(),
    }
}

fn parent_env() -> Vec<(String, String)> {
    vec![("PATH".into(), "/usr/bin:/bin".into())]
}

fn reaper() -> Reaper {
    Reaper::new(
        PathBuf::from(env!("CARGO_BIN_EXE_corral-tools-reaper")),
        Vec::new(),
    )
}

/// Whether `pid` is still a live process (a zombie counts as gone).
fn alive(pid: u32) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("ps");
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

fn gone_within(pid: u32, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !alive(pid)
}

#[tokio::test]
async fn tp_mcp_100_a_server_runs_under_the_agent_limits() {
    let (mut server, mut stdout, _stdin) = McpProcess::spawn_with(
        &bash("ulimit -t; ulimit -n; ulimit -f; ulimit -Hf"),
        parent_env(),
        Some(&reaper()),
    )
    .expect("starts");
    let mut said = String::new();
    tokio::time::timeout(Duration::from_secs(10), stdout.read_to_string(&mut said))
        .await
        .expect("it ends")
        .expect("read");
    server.stop(Duration::from_millis(200)).await;
    let l = Limits::AGENT;
    // bash counts file size in 1024-byte blocks.
    let want = [
        l.cpu_seconds,
        l.open_files,
        l.file_size_bytes / 1024,
        l.file_size_bytes / 1024,
    ]
    .map(|n| n.to_string());
    assert_eq!(said.lines().collect::<Vec<_>>(), want, "{said}");
}

#[tokio::test]
async fn tp_mcp_101_a_reaper_watches_a_server_and_leaves_when_it_s_stopped_or_dropped() {
    let (mut stopped, _out, _in) =
        McpProcess::spawn_with(&bash("sleep 30"), parent_env(), Some(&reaper())).expect("starts");
    let watcher = stopped.reaper_id().expect("a reaper");
    assert!(alive(watcher), "the reaper watches while the server runs");
    stopped.stop(Duration::from_millis(200)).await;
    assert!(
        gone_within(watcher, Duration::from_secs(2)),
        "stop dismisses the reaper"
    );

    let (dropped, _out, _in) =
        McpProcess::spawn_with(&bash("sleep 30"), parent_env(), Some(&reaper())).expect("starts");
    let watcher = dropped.reaper_id().expect("a reaper");
    drop(dropped);
    assert!(
        gone_within(watcher, Duration::from_secs(2)),
        "dropping dismisses the reaper"
    );
}

#[tokio::test]
async fn tp_mcp_102_a_server_whose_reaper_can_t_start_doesn_t_run() {
    let missing = Reaper::new(PathBuf::from("/nonexistent/corral-reaper"), Vec::new());
    let started = McpProcess::spawn_with(&bash("sleep 30"), parent_env(), Some(&missing));
    let Err(McpError::Launch(why)) = started else {
        panic!("the server ran without a reaper");
    };
    assert!(why.contains("reaper"), "{why}");
}
