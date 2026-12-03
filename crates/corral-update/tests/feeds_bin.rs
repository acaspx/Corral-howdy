//! TP-UPD-07: `corral-update-feeds`, which the release workflow runs when a release is published.
//! It reads the feeds as they stand (none the first time), adds the release, and writes both
//! feeds twice: for GitHub (archives on the release) and for the website (archives beside the
//! feeds). A release older than its feed, or a missing signature, writes nothing.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corral-update-feeds-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir); // A leftover from an earlier run, if any.
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn run(dir: &Path, tag: &str, current: &Path) -> std::process::Output {
    std::fs::write(dir.join("Corral.app.tar.gz.sig"), "c2lnbmF0dXJl\n").expect("sig");
    std::fs::write(dir.join("notes.md"), "What changed.\n").expect("notes");
    Command::new(env!("CARGO_BIN_EXE_corral-update-feeds"))
        .args(["--tag", tag])
        .args([
            "--archive",
            &format!(
                "Corral-{}-macos-arm64.app.tar.gz",
                tag.trim_start_matches('v')
            ),
        ])
        .arg("--signature")
        .arg(dir.join("Corral.app.tar.gz.sig"))
        .arg("--notes")
        .arg(dir.join("notes.md"))
        .args(["--date", "2026-12-03T18:00:00Z"])
        .arg("--current")
        .arg(current)
        .arg("--out")
        .arg(dir.join("out"))
        .output()
        .expect("runs")
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("read")).expect("json")
}

#[test]
fn tp_upd_07_the_first_release_writes_both_feeds_for_github_and_the_website() {
    let dir = scratch();
    let current = dir.join("current");
    std::fs::create_dir_all(&current).expect("current");
    let out = run(&dir, "v0.2.0", &current);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stable = read(&dir.join("out/github/stable.json"));
    assert_eq!(stable["version"], "0.2.0");
    assert_eq!(stable["notes"], "What changed.");
    assert_eq!(
        stable["platforms"]["darwin-aarch64"]["signature"],
        "c2lnbmF0dXJl"
    );
    assert_eq!(
        stable["platforms"]["darwin-aarch64"]["url"],
        "https://github.com/acaspx/Corral-howdy/releases/download/v0.2.0/Corral-0.2.0-macos-arm64.app.tar.gz"
    );
    assert_eq!(read(&dir.join("out/github/beta.json"))["version"], "0.2.0");
    let site = read(&dir.join("out/website/stable.json"));
    assert_eq!(
        site["platforms"]["darwin-aarch64"]["url"],
        "https://studioacas.com/corral/updates/Corral-0.2.0-macos-arm64.app.tar.gz"
    );
    assert_eq!(read(&dir.join("out/website/beta.json"))["version"], "0.2.0");
}

#[test]
fn tp_upd_07_a_beta_leaves_the_stable_feed_as_it_was() {
    let dir = scratch();
    let current = dir.join("current");
    std::fs::create_dir_all(&current).expect("current");
    assert!(run(&dir, "v0.2.0", &current).status.success());
    for feed in ["stable.json", "beta.json"] {
        std::fs::copy(dir.join("out/github").join(feed), current.join(feed)).expect("copy");
    }
    std::fs::remove_dir_all(dir.join("out")).expect("clear");
    let out = run(&dir, "v0.3.0-beta.1", &current);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        read(&dir.join("out/github/stable.json"))["version"],
        "0.2.0"
    );
    assert_eq!(
        read(&dir.join("out/github/beta.json"))["version"],
        "0.3.0-beta.1"
    );
}

#[test]
fn tp_upd_07_an_older_release_or_a_bad_input_writes_nothing() {
    let dir = scratch();
    let current = dir.join("current");
    std::fs::create_dir_all(&current).expect("current");
    assert!(run(&dir, "v0.2.0", &current).status.success());
    std::fs::copy(
        dir.join("out/github/stable.json"),
        current.join("stable.json"),
    )
    .expect("copy");
    std::fs::remove_dir_all(dir.join("out")).expect("clear");
    let out = run(&dir, "v0.1.0", &current);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("older than 0.2.0"));
    assert!(!dir.join("out").exists());

    std::fs::write(current.join("beta.json"), "{ not json").expect("damage");
    let out = run(&dir, "v0.3.0", &current);
    assert!(!out.status.success(), "a damaged feed isn't overwritten");
    assert!(!dir.join("out").exists());
}
