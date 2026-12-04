//! TP-ACP-07: the reaper (security model T26; security review 2026-12-03, open item 1). macOS has
//! no parent-death signal, so a CLI agent whose host is force-quit or crashes would keep running,
//! with everything it started, outside the gate. Each agent therefore starts with a reaper: a
//! small process holding a pipe from Corral. When the pipe closes without Corral saying it's
//! done, Corral is gone, and the reaper takes down the agent's process group: SIGTERM, then
//! SIGKILL after the grace. When Corral stops the agent itself, it tells the reaper it's done,
//! and the reaper leaves without signalling anything.
//!
//! `corral-fake-host` plays Corral: it starts an agent that ignores SIGTERM, with the reaper,
//! and waits to be killed. `corral-reaper` is the reaper; the app runs itself with `--reap`.
#![cfg(all(unix, feature = "test-support"))]

use corral_adapters::acp::{AgentCommand, AgentProcess, REAP_FLAG, Reaper, reap_if_asked};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corral-reaper-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir); // A leftover from an earlier run, if any.
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

fn reaper() -> Reaper {
    Reaper::new(
        PathBuf::from(env!("CARGO_BIN_EXE_corral-reaper")),
        Vec::new(),
    )
}

/// Whether `pid` is still a live process (a zombie counts as gone).
fn alive(pid: &str) -> bool {
    let out = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .expect("ps");
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

fn gone_within(pid: &str, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !alive(pid)
}

fn read_pid(path: &Path) -> String {
    for _ in 0..400 {
        if let Ok(pid) = std::fs::read_to_string(path) {
            let pid = pid.trim().to_owned();
            if !pid.is_empty() {
                return pid;
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("no PID in {}", path.display());
}

/// An agent that ignores SIGTERM and starts a child that does too. It writes the child's PID,
/// then its own (the group's leader).
fn stubborn(dir: &Path) -> AgentCommand {
    let child = dir.join("child.pid");
    let leader = dir.join("leader.pid");
    AgentCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec![
            "-c".into(),
            format!(
                "trap '' TERM; (trap '' TERM; while true; do sleep 1; done) & echo $! > '{}'; echo $$ > '{}'; while true; do sleep 1; done",
                child.display(),
                leader.display()
            ),
        ],
        cwd: dir.to_path_buf(),
        mapped: Vec::new(),
    }
}

#[test]
fn tp_acp_07_when_corral_is_killed_the_reaper_takes_down_the_agent_and_its_children() {
    let dir = scratch("killed");
    let mut host = Command::new(env!("CARGO_BIN_EXE_corral-fake-host"))
        .args(["--dir", dir.to_str().expect("utf-8")])
        .args(["--reaper", env!("CARGO_BIN_EXE_corral-reaper")])
        .stdin(Stdio::null())
        .spawn()
        .expect("the fake host starts");
    let leader = read_pid(&dir.join("leader.pid"));
    let child = read_pid(&dir.join("child.pid"));
    assert!(
        alive(&leader) && alive(&child),
        "the agent and its child run"
    );

    // Force-quit: SIGKILL, which nothing can catch.
    let killed = Command::new("/bin/kill")
        .args(["-s", "KILL", &host.id().to_string()])
        .status()
        .expect("kill");
    assert!(killed.success());
    host.wait().expect("the host is reaped");

    // The grace is 2 s, then SIGKILL; both ignore SIGTERM.
    assert!(
        gone_within(&leader, Duration::from_secs(6)),
        "the agent outlived Corral"
    );
    assert!(
        gone_within(&child, Duration::from_secs(1)),
        "the agent's child outlived Corral"
    );
}

#[tokio::test]
async fn tp_acp_07_stopping_the_agent_dismisses_its_reaper() {
    let dir = scratch("stopped");
    let (mut process, _stdout, _stdin) =
        AgentProcess::spawn_with(&stubborn(&dir), Vec::new(), Some(&reaper())).expect("spawn");
    let leader = read_pid(&dir.join("leader.pid"));
    let watcher = process.reaper_id().expect("a reaper").to_string();
    assert!(alive(&watcher), "the reaper watches while the agent runs");
    process.stop(Duration::from_millis(300)).await;
    assert!(
        gone_within(&leader, Duration::from_secs(2)),
        "stop takes down the agent"
    );
    assert!(
        gone_within(&watcher, Duration::from_secs(2)),
        "the reaper leaves once Corral says it's done"
    );
}

#[tokio::test]
async fn tp_acp_07_dropping_the_process_dismisses_its_reaper_too() {
    let dir = scratch("dropped");
    let (process, _stdout, _stdin) =
        AgentProcess::spawn_with(&stubborn(&dir), Vec::new(), Some(&reaper())).expect("spawn");
    let leader = read_pid(&dir.join("leader.pid"));
    let watcher = process.reaper_id().expect("a reaper").to_string();
    drop(process);
    assert!(
        gone_within(&leader, Duration::from_secs(2)),
        "nothing outlives a dropped run"
    );
    assert!(
        gone_within(&watcher, Duration::from_secs(2)),
        "nor does its reaper"
    );
}

#[tokio::test]
async fn tp_acp_07_an_agent_whose_reaper_can_t_start_doesn_t_run() {
    let dir = scratch("noreaper");
    let missing = Reaper::new(dir.join("not-a-reaper"), Vec::new());
    let Err(e) = AgentProcess::spawn_with(&stubborn(&dir), Vec::new(), Some(&missing)) else {
        panic!("the agent ran without a reaper");
    };
    assert!(e.to_string().contains("reaper"), "{e}");
    // It may have written its PID before it was stopped; if so, it's gone.
    std::thread::sleep(Duration::from_millis(300));
    if let Ok(pid) = std::fs::read_to_string(dir.join("leader.pid")) {
        assert!(
            gone_within(pid.trim(), Duration::from_secs(2)),
            "the agent kept running"
        );
    }
}

#[test]
fn tp_acp_07_only_reap_and_a_group_number_start_the_reaper() {
    let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        reap_if_asked(args(&["corral"])),
        None,
        "the app starts as the app"
    );
    assert_eq!(reap_if_asked(args(&["corral", "--other"])), None);
    // A bad group number ends the reaper with an error before it reads anything.
    for bad in [
        &["corral", REAP_FLAG][..],
        &["corral", REAP_FLAG, "x"],
        &["corral", REAP_FLAG, "0"],
        &["corral", REAP_FLAG, "1"],
    ] {
        assert_eq!(reap_if_asked(args(bad)), Some(2), "{bad:?}");
    }
}
