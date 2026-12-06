//! Corral desktop entry point.
// Prevents an extra console window on Windows release builds (not a target today; harmless on macOS).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `corral --reap <group>` is a CLI agent's reaper, started by Corral itself: it runs before
    // anything else and never opens a window (T26, TP-ACP-07).
    if let Some(code) = corral_adapters::acp::reap_if_asked(std::env::args()) {
        std::process::exit(code);
    }
    corral_desktop_lib::run();
}
