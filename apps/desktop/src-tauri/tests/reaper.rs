//! TP-ACP-07: the app is its own reaper (security model T26). `corral --reap <group>` runs the
//! reaper and nothing else: no window, no Tauri. Claude Code's driver starts each run's agent
//! with it, so a force-quit or crashed Corral doesn't leave the agent running
//! (crates/corral-adapters/tests/acp_reaper.rs tests the reaping itself).
#![cfg(unix)]

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn app() -> Command {
    Command::new(env!("CARGO_BIN_EXE_corral-desktop"))
}

fn finishes_within(child: &mut std::process::Child, wait: Duration) -> Option<i32> {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().expect("try_wait") {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill(); // It hung; don't leave it behind.
    None
}

#[test]
fn tp_acp_07_the_app_refuses_a_group_it_won_t_touch() {
    for bad in [
        &["--reap"][..],
        &["--reap", "1"],
        &["--reap", "0"],
        &["--reap", "x"],
    ] {
        let mut child = app()
            .args(bad)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the app starts");
        assert_eq!(
            finishes_within(&mut child, Duration::from_secs(5)),
            Some(2),
            "{bad:?}"
        );
    }
}

#[test]
fn tp_acp_07_the_app_as_reaper_leaves_when_told_it_s_done() {
    // A group of our own to watch: a shell that sleeps.
    let mut sleeper = {
        use std::os::unix::process::CommandExt;
        Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .process_group(0)
            .spawn()
            .expect("sleeper")
    };
    let group = sleeper.id().to_string();
    let mut reaper = app()
        .args(["--reap", &group])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the app starts as a reaper");
    let mut pipe = reaper.stdin.take().expect("its pipe");
    writeln!(pipe, "done").expect("done");
    drop(pipe);
    assert_eq!(
        finishes_within(&mut reaper, Duration::from_secs(5)),
        Some(0)
    );
    assert!(
        sleeper.try_wait().expect("try_wait").is_none(),
        "done leaves the group alone"
    );
    sleeper.kill().expect("kill the sleeper");
    sleeper.wait().expect("reap the sleeper");
}

#[test]
fn tp_acp_07_the_app_as_reaper_takes_the_group_down_when_its_pipe_closes() {
    let mut sleeper = {
        use std::os::unix::process::CommandExt;
        Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .process_group(0)
            .spawn()
            .expect("sleeper")
    };
    let group = sleeper.id().to_string();
    let mut reaper = app()
        .args(["--reap", &group])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the app starts as a reaper");
    drop(reaper.stdin.take());
    assert_eq!(
        finishes_within(&mut reaper, Duration::from_secs(5)),
        Some(0)
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut ended = None;
    while Instant::now() < deadline && ended.is_none() {
        ended = sleeper.try_wait().expect("try_wait");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(ended.is_some(), "the group outlived its closed pipe");
}
