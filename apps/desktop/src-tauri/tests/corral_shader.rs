//! TP-GLASS-06: a Corral built with `--features native` has the corral's compiled shader next to
//! its binary, so a fresh clone's `tauri dev` draws the liquid glass and not plain glass.
//! `swift build`, which swift-rs runs, doesn't compile Metal (ADR-001, pitfall 2), so the build
//! script compiles `CorralGlass.metal` with `xcrun metal` and puts `CorralGlass.metallib` beside
//! the binary, where `CorralShaders` looks first. Runs on macOS with the feature: CI's native job.
#![cfg(all(target_os = "macos", feature = "native"))]

use std::path::Path;

#[test]
fn tp_glass_06_the_corral_shader_is_compiled_next_to_the_binary() {
    let exe = std::env::current_exe().expect("this test's own path");
    // target/<profile>/deps/<test> → target/<profile>, where the app's binary is.
    let profile = exe
        .parent()
        .and_then(Path::parent)
        .expect("the build's profile folder");
    let metallib = profile.join("CorralGlass.metallib");
    let bytes = std::fs::read(&metallib)
        .unwrap_or_else(|e| panic!("no compiled shader at {}: {e}", metallib.display()));
    assert!(
        bytes.starts_with(b"MTLB"),
        "{} isn't a Metal library",
        metallib.display()
    );
}
