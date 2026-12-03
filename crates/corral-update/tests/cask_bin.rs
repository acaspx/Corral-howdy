//! TP-BREW-04: `corral-cask`, which the publish workflow runs for a release. It reads the tap's
//! cask as it stands (none the first time) and writes the next one; a beta, a bad checksum or a
//! release older than the cask writes nothing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

const SUM: &str = "4f6b0c7d9e1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4"; // gitleaks:allow

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corral-cask-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir); // A leftover from an earlier run, if any.
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn run(tag: &str, sum: &str, current: &Path, out: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_corral-cask"))
        .args(["--tag", tag, "--sha256", sum, "--current"])
        .arg(current)
        .arg("--out")
        .arg(out)
        .output()
        .expect("corral-cask runs")
}

#[test]
fn tp_brew_04_writes_the_first_cask_and_the_next() {
    let dir = scratch();
    let out = dir.join("corral.rb");
    let first = run("v0.2.0", SUM, &dir.join("none.rb"), &out);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let text = std::fs::read_to_string(&out).expect("cask");
    assert!(text.contains("  version \"0.2.0\"\n"), "{text}");

    let next = dir.join("next.rb");
    let second = run("v0.3.0", SUM, &out, &next);
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    assert!(
        std::fs::read_to_string(&next)
            .expect("cask")
            .contains("  version \"0.3.0\"\n")
    );
}

#[test]
fn tp_brew_04_a_beta_an_older_release_or_a_bad_checksum_writes_nothing() {
    let dir = scratch();
    let current = dir.join("corral.rb");
    assert!(
        run("v0.3.0", SUM, &dir.join("none.rb"), &current)
            .status
            .success()
    );
    for (tag, sum) in [("v0.4.0-beta.1", SUM), ("v0.2.0", SUM), ("v0.4.0", "abc")] {
        let out = dir.join("out.rb");
        let r = run(tag, sum, &current, &out);
        assert!(!r.status.success(), "{tag} {sum}");
        assert!(!out.exists(), "{tag} wrote a cask");
        assert!(!String::from_utf8_lossy(&r.stderr).is_empty());
    }
}
