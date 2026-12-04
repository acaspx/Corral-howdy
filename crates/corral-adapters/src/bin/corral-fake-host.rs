//! Plays Corral for the reaper's test (TP-ACP-07): starts an agent that ignores SIGTERM, and a
//! child of it that does too, with the reaper given watching them, then waits to be killed.
//! Never built into the app.
//!
//! ```text
//! corral-fake-host --dir DIR --reaper PATH
//! ```
//!
//! The agent writes its child's PID to DIR/child.pid, then its own to DIR/leader.pid.

use corral_adapters::acp::{AgentCommand, AgentProcess, Reaper};
use std::path::PathBuf;

fn flag(name: &str) -> Option<String> {
    std::env::args().skip_while(|a| a != name).nth(1)
}

fn main() {
    let (Some(dir), Some(reaper)) = (flag("--dir"), flag("--reaper")) else {
        eprintln!("corral-fake-host: --dir and --reaper are required");
        std::process::exit(2);
    };
    let dir = PathBuf::from(dir);
    let command = AgentCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec![
            "-c".into(),
            format!(
                "trap '' TERM; (trap '' TERM; while true; do sleep 1; done) & echo $! > '{}'; echo $$ > '{}'; while true; do sleep 1; done",
                dir.join("child.pid").display(),
                dir.join("leader.pid").display()
            ),
        ],
        cwd: dir.clone(),
        mapped: Vec::new(),
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("corral-fake-host: {e}");
            std::process::exit(1);
        }
    };
    runtime.block_on(async {
        let reaper = Reaper::new(PathBuf::from(reaper), Vec::new());
        let started = AgentProcess::spawn_with(&command, Vec::new(), Some(&reaper));
        let Ok((_process, _stdout, _stdin)) = started else {
            eprintln!("corral-fake-host: the agent didn't start");
            std::process::exit(1);
        };
        // Wait to be killed, holding the agent and its reaper's pipe.
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
}
