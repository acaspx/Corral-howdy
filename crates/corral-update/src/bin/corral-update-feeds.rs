//! Writes Corral's update feeds for a published release (TP-UPD-07; docs/08-releasing.md). The
//! release workflow runs it when a draft release is published:
//!
//! ```text
//! corral-update-feeds --tag v0.2.0 --archive Corral-0.2.0-macos-arm64.app.tar.gz \
//!   --signature Corral-0.2.0-macos-arm64.app.tar.gz.sig --notes notes.md \
//!   --date 2026-12-03T18:00:00Z --current <dir with the feeds as they stand> --out <dir>
//! ```
//!
//! It writes `<out>/github/{stable,beta}.json` (archives on the GitHub release) and
//! `<out>/website/{stable,beta}.json` (archives beside the feeds on the website). A feed missing
//! from `--current` is one there hasn't been yet; a damaged one, a release older than its feed or
//! a missing input stops it before anything is written.

use corral_update::{Feeds, Manifest, publish};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Where GitHub serves a release's assets.
const GITHUB_RELEASES: &str = "https://github.com/acaspx/Corral-howdy/releases/download";

struct Args {
    tag: String,
    archive: String,
    signature: PathBuf,
    notes: PathBuf,
    date: String,
    current: PathBuf,
    out: PathBuf,
}

fn args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let (mut tag, mut archive, mut signature, mut notes, mut date, mut current, mut out) =
        (None, None, None, None, None, None, None);
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--tag" => tag = Some(value),
            "--archive" => archive = Some(value),
            "--signature" => signature = Some(PathBuf::from(value)),
            "--notes" => notes = Some(PathBuf::from(value)),
            "--date" => date = Some(value),
            "--current" => current = Some(PathBuf::from(value)),
            "--out" => out = Some(PathBuf::from(value)),
            other => return Err(format!("unknown flag {other}")),
        }
    }
    let need = |name: &str| format!("{name} is required");
    Ok(Args {
        tag: tag.ok_or_else(|| need("--tag"))?,
        archive: archive.ok_or_else(|| need("--archive"))?,
        signature: signature.ok_or_else(|| need("--signature"))?,
        notes: notes.ok_or_else(|| need("--notes"))?,
        date: date.ok_or_else(|| need("--date"))?,
        current: current.ok_or_else(|| need("--current"))?,
        out: out.ok_or_else(|| need("--out"))?,
    })
}

fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A feed as it stands: none if it isn't there yet, an error if it's damaged.
fn current(path: &Path) -> Result<Option<Manifest>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{} is damaged: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write(dir: &Path, feeds: &Feeds) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, feed) in [("stable.json", &feeds.stable), ("beta.json", &feeds.beta)] {
        let Some(feed) = feed else { continue };
        let json = serde_json::to_vec_pretty(feed).map_err(|e| format!("{name}: {e}"))?;
        let path = dir.join(name);
        std::fs::write(&path, json).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let a = args()?;
    let signature = read_text(&a.signature)?;
    let signature = signature.trim();
    if signature.is_empty() {
        return Err(format!("{} is empty", a.signature.display()));
    }
    let notes = read_text(&a.notes)?;
    let version = a.tag.trim_start_matches('v');
    let url = format!("{GITHUB_RELEASES}/{}/{}", a.tag, a.archive);
    let published = Manifest::new(version, notes.trim(), &a.date, signature, &url);
    let now = Feeds {
        stable: current(&a.current.join("stable.json"))?,
        beta: current(&a.current.join("beta.json"))?,
    };
    let github = publish(published, now).map_err(|e| e.to_string())?;
    let on_site = |m: &Option<Manifest>| m.as_ref().map(Manifest::on_website).transpose();
    let website = Feeds {
        stable: on_site(&github.stable).map_err(|e| e.to_string())?,
        beta: on_site(&github.beta).map_err(|e| e.to_string())?,
    };
    write(&a.out.join("github"), &github)?;
    write(&a.out.join("website"), &website)?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("corral-update-feeds: {e}");
            ExitCode::from(1)
        }
    }
}
