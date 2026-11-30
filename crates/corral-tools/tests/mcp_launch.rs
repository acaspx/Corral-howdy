//! Starting an MCP server (M5 item 6; security model T14, T23, T29; TP-MCP-17, TP-MAN-04, 05).
//! A server is a program with the user's rights, so Corral starts only the program the user
//! added: by absolute path, and only while its SHA-256 is the one recorded. It runs in its own
//! process group with a scrubbed environment: the few variables a program needs to run, plus the
//! secrets named for that server, read from the Keychain by the caller. Nothing else of Corral's
//! environment, and no secret, is ever printed.

use corral_tools::mcp::{McpCommand, McpError, McpProcess, sha256_file};
use std::path::PathBuf;
use tokio::io::AsyncReadExt;

const ENV: &str = "/usr/bin/env";

fn command(sha256: String) -> McpCommand {
    McpCommand {
        program: PathBuf::from(ENV),
        sha256,
        args: Vec::new(),
        cwd: std::env::temp_dir(),
        secrets: vec![("NOTES_TOKEN".into(), "made-up-notes-token".into())], // gitleaks:allow
    }
}

fn parent_env() -> Vec<(String, String)> {
    vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("HOME".into(), "/Users/someone".into()),
        ("ANTHROPIC_API_KEY".into(), "made-up-anthropic-key".into()), // gitleaks:allow
        ("NOTES_TOKEN".into(), "from-the-parent".into()),
    ]
}

#[tokio::test]
async fn tp_mcp_17_a_server_gets_only_what_it_needs_and_its_own_secrets() {
    let pinned = sha256_file(&PathBuf::from(ENV)).expect("hash");
    let (mut server, mut stdout, _stdin) =
        McpProcess::spawn(&command(pinned), parent_env()).expect("starts");
    let mut out = String::new();
    stdout.read_to_string(&mut out).await.expect("read");
    // macOS may add its own text-encoding variable to any process; it isn't Corral's.
    let mut lines: Vec<&str> = out.lines().filter(|l| !l.starts_with("__CF_")).collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "HOME=/Users/someone",
            "NOTES_TOKEN=made-up-notes-token",
            "PATH=/usr/bin:/bin",
        ],
        "the named secret wins over the parent's, and no other key gets through"
    );
    server.stop(std::time::Duration::from_secs(1)).await;
}

#[tokio::test]
async fn tp_man_04_a_changed_program_doesn_t_start() {
    let wrong = "0".repeat(64);
    assert!(matches!(
        McpProcess::spawn(&command(wrong), parent_env()),
        Err(McpError::Changed(_))
    ));
}

#[tokio::test]
async fn tp_man_04_a_program_must_be_named_by_absolute_path() {
    let mut relative = command(String::new());
    relative.program = PathBuf::from("env");
    assert!(matches!(
        McpProcess::spawn(&relative, parent_env()),
        Err(McpError::Launch(_))
    ));
}

#[test]
fn tp_man_05_a_server_s_secrets_are_never_printed() {
    let printed = format!("{:?}", command("ab".into()));
    assert!(printed.contains("NOTES_TOKEN"), "the name shows: {printed}");
    assert!(
        !printed.contains("made-up-notes-token"),
        "the value never does: {printed}"
    );
}
