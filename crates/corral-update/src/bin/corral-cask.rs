//! Writes Corral's Homebrew cask for a published release (TP-BREW-04; docs/08-releasing.md). The
//! publish workflow runs it, then puts the result in `acaspx/homebrew-corral`:
//!
//! ```text
//! corral-cask --tag v0.2.0 --sha256 <the disk image's SHA-256> --current <the cask as it stands> \
//!   --out <file>
//! ```
//!
//! A `--current` file that isn't there is a first release. A beta, a bad checksum, a damaged
//! current cask or a release older than it stops it before anything is written.

use corral_update::cask::next_cask;
use std::path::PathBuf;
use std::process::ExitCode;

struct Args {
    tag: String,
    sha256: String,
    current: PathBuf,
    out: PathBuf,
}

fn args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let (mut tag, mut sha256, mut current, mut out) = (None, None, None, None);
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--tag" => tag = Some(value),
            "--sha256" => sha256 = Some(value),
            "--current" => current = Some(PathBuf::from(value)),
            "--out" => out = Some(PathBuf::from(value)),
            other => return Err(format!("unknown flag {other}")),
        }
    }
    let need = |name: &str| format!("{name} is required");
    Ok(Args {
        tag: tag.ok_or_else(|| need("--tag"))?,
        sha256: sha256.ok_or_else(|| need("--sha256"))?,
        current: current.ok_or_else(|| need("--current"))?,
        out: out.ok_or_else(|| need("--out"))?,
    })
}

fn run() -> Result<(), String> {
    let a = args()?;
    let current = match std::fs::read_to_string(&a.current) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", a.current.display())),
    };
    let text = next_cask(&a.tag, &a.sha256, current.as_deref()).map_err(|e| e.to_string())?;
    std::fs::write(&a.out, text).map_err(|e| format!("{}: {e}", a.out.display()))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("corral-cask: {e}");
            ExitCode::from(1)
        }
    }
}
