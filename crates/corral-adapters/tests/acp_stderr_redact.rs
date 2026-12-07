//! TP-SEC-04: what a CLI agent prints to stderr reaches Corral's errors and the run's trace with
//! anything key-shaped redacted (security model T6). An agent that echoes its environment or a
//! failed request's headers can't put a key in the history.
#![cfg(unix)]

use corral_adapters::acp::{AgentCommand, AgentProcess};
use corral_core::redact::REDACTED;
use std::path::PathBuf;
use std::time::Duration;

const KEY: &str = "sk-ant-api03-StderrCanaryQ7v2LmN9pRt4s-Wq9z"; // gitleaks:allow (made-up)

#[tokio::test]
async fn tp_sec_04_an_agent_s_stderr_is_redacted() {
    let command = AgentCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec![
            "-c".into(),
            format!("echo 'auth failed for {KEY}' >&2; sleep 5"),
        ],
        cwd: std::env::temp_dir(),
        mapped: Vec::new(),
    };
    let (mut process, _stdout, _stdin) = AgentProcess::spawn(&command, Vec::new()).expect("spawn");
    let mut tail = String::new();
    for _ in 0..100 {
        tail = process.stderr_tail();
        if tail.contains("auth failed") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    process.stop(Duration::from_millis(200)).await;
    assert!(
        tail.contains("auth failed"),
        "stderr never arrived: {tail:?}"
    );
    assert!(!tail.contains(KEY), "{tail}");
    assert!(tail.contains(REDACTED), "{tail}");
}
