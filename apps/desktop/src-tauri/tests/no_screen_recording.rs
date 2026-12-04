//! TP-GLASS-04: Corral never asks for Screen Recording (security model T17, ADR-010; security
//! review 2026-12-03). The corral's glass is the system's Liquid Glass, or the wallpaper file as a
//! fallback, never a capture of the screen. So no source calls a screen-capture API, and neither
//! the app's Info.plist nor its entitlements mention one: macOS would then never show the prompt.

use std::path::{Path, PathBuf};

/// The APIs that capture the screen or ask for that permission.
const CAPTURE: &[&str] = &[
    "CGRequestScreenCaptureAccess",
    "CGPreflightScreenCaptureAccess",
    "CGWindowListCreateImage",
    "CGDisplayCreateImage",
    "CGDisplayStream",
    "ScreenCaptureKit",
    "SCShareableContent",
    "SCStream",
    "SCScreenshotManager",
    "NSScreenCaptureUsageDescription",
    "screen-capture",
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn swift_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            swift_sources(&path, out);
        } else if path
            .extension()
            .is_some_and(|e| e == "swift" || e == "m" || e == "h")
        {
            out.push(path);
        }
    }
}

fn mentions(path: &Path) -> Vec<&'static str> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    CAPTURE
        .iter()
        .copied()
        .filter(|api| text.contains(api))
        .collect()
}

#[test]
fn tp_glass_04_no_source_captures_the_screen() {
    let mut files = Vec::new();
    swift_sources(&repo().join("native/CorralNative/Sources"), &mut files);
    assert!(
        files.len() > 10,
        "found only {} Swift files; wrong folder?",
        files.len()
    );
    for file in files {
        let found = mentions(&file);
        assert!(found.is_empty(), "{} uses {found:?}", file.display());
    }
}

#[test]
fn tp_glass_04_the_app_doesn_t_declare_screen_recording() {
    let app = repo().join("apps/desktop/src-tauri");
    for plist in ["Info.plist", "Entitlements.plist"] {
        let found = mentions(&app.join(plist));
        assert!(found.is_empty(), "{plist} mentions {found:?}");
    }
}
