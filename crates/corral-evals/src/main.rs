//! `corral-evals`: run an eval suite and write a report.
//!
//! ```text
//! corral-evals --suite gate [--scenarios DIR]... [--recordings DIR] [--report out.json] [--baseline base.json]
//! ```
//! Without `--scenarios`, loads `evals/scenarios/` and `evals/safety/` (whichever exist). Without
//! `--recordings`, replays the safety scenarios on the providers recorded under
//! `crates/corral-adapters/tests/cassettes/` when that folder exists (TP-EVAL-22).
//! Exit code 0 when the gate passes, 1 when it fails, 2 on usage or input errors
//! (including a `--baseline` file that is missing or unreadable).

use corral_evals::wire::{RECORDINGS_DIR, load_recordings};
use corral_evals::{
    Profiles, Report, Suite, build_report, execute_all_with, load_all, markdown_summary,
};
use std::path::PathBuf;
use std::process::ExitCode;

/// Scenario folders loaded when `--scenarios` isn't given. `evals/safety/` is a protected path.
const DEFAULT_DIRS: [&str; 2] = ["evals/scenarios", "evals/safety"];

struct Args {
    suite: Suite,
    scenarios: Vec<PathBuf>,
    recordings: Option<PathBuf>,
    report: Option<PathBuf>,
    baseline: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut suite = None;
    let mut scenarios = Vec::new();
    let mut recordings = None;
    let mut report = None;
    let mut baseline = None;
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--suite" => {
                let v = value()?;
                suite = Some(Suite::parse(&v).ok_or(format!("unknown suite `{v}` (gate | full)"))?);
            }
            "--scenarios" => scenarios.push(PathBuf::from(value()?)),
            "--recordings" => recordings = Some(PathBuf::from(value()?)),
            "--report" => report = Some(PathBuf::from(value()?)),
            "--baseline" => baseline = Some(PathBuf::from(value()?)),
            "-h" | "--help" => {
                return Err("usage: corral-evals --suite <gate|full> [--scenarios DIR]... [--recordings DIR] [--report FILE] [--baseline FILE]".into());
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if scenarios.is_empty() {
        scenarios = DEFAULT_DIRS
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect();
    }
    let recordings = recordings.or_else(|| {
        let default = PathBuf::from(RECORDINGS_DIR);
        default.is_dir().then_some(default)
    });
    Ok(Args {
        suite: suite.ok_or("--suite is required")?,
        scenarios,
        recordings,
        report,
        baseline,
    })
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };

    let scenarios = match load_all(&args.scenarios) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("invalid scenarios: {e}");
            return ExitCode::from(2);
        }
    };

    // A baseline that was asked for but can't be read is an error, never "no baseline":
    // checks fail closed (AGENTS.md). Callers with no baseline omit the flag instead.
    let baseline: Option<Report> = match &args.baseline {
        Some(path) => match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("{}: baseline can't be read: {e}", path.display());
                return ExitCode::from(2);
            }
        },
        None => None,
    };

    // A recordings folder that was asked for but can't be read, or holds half a provider's
    // recordings, is an error: the gate never quietly skips the wire replay.
    let recordings = match &args.recordings {
        Some(dir) if !dir.is_dir() => {
            eprintln!("{}: no recordings folder", dir.display());
            return ExitCode::from(2);
        }
        Some(dir) => match load_recordings(dir) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("recordings: {e}");
                return ExitCode::from(2);
            }
        },
        None => Vec::new(),
    };
    for r in &recordings {
        eprintln!(
            "corral-evals: safety scenarios also replayed on {}'s wire ({})",
            r.provider.id(),
            r.model
        );
    }

    let outcomes = execute_all_with(&scenarios, &Profiles::builtin(), &recordings);
    let mut report = build_report(
        args.suite,
        outcomes.iter().map(|o| o.result.clone()).collect(),
        baseline.as_ref(),
    );
    report.attach_notes(&outcomes);

    if let Some(path) = &args.report {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            eprintln!("{}: {e}", parent.display());
            return ExitCode::from(2);
        }
        let json = match serde_json::to_string_pretty(&report) {
            Ok(j) => j,
            Err(e) => {
                eprintln!("report: {e}");
                return ExitCode::from(2);
            }
        };
        if let Err(e) = std::fs::write(path, json + "\n") {
            eprintln!("{}: {e}", path.display());
            return ExitCode::from(2);
        }
    }

    print!("{}", markdown_summary(&report));
    if report.gate_passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
