//! The reaper as a program of its own, for this crate's tests (TP-ACP-07). The app is its own
//! reaper: its `main` calls [`reap_if_asked`] first. Never built into the app.

use corral_adapters::acp::reap_if_asked;

fn main() {
    std::process::exit(reap_if_asked(std::env::args()).unwrap_or(2));
}
