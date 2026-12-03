//! Generates Tauri's context (config, capabilities, icons) at compile time. With the `native`
//! feature (ADR-001) it also builds the CorralNative Swift package and links it, and compiles the
//! corral's shader beside the binary (TP-GLASS-06).

/// The app's own commands. Declaring them makes each one a permission (`allow-<command>`) that a
/// window must be granted in `capabilities/`; anything not granted is refused (T10, TP-IPC-05).
const COMMANDS: &[&str] = &[
    "provider_key_status",
    "identify_provider_key",
    "connect_provider_key",
    "remove_provider_key",
    "provider_tools",
    "set_provider_tool",
    "recent_runs",
    "run_trace",
    "corral_settings",
    "set_corral_shown",
    "set_keep_order_fixed",
    "take_open_run",
    "agent_policies",
    "save_agent_policy",
    "agent_editor",
    "save_agent",
    "chatgpt_status",
    "chatgpt_sign_in",
    "chatgpt_cancel_sign_in",
    "chatgpt_sign_out",
    "chatgpt_welcomed",
    "open_manage_usage",
    "claude_code_status",
    "add_claude_code",
    "remove_claude_code",
    "mcp_servers",
    "add_mcp_server",
    "add_mcp_remote",
    "sign_in_mcp_remote",
    "sign_out_mcp_remote",
    "remove_mcp_server",
    "approve_mcp_server",
    "set_mcp_tool_rule",
    "set_mcp_trusted",
    "custom_agents",
    "choose_agent_manifest",
    "import_agent_manifest",
    "remove_custom_agent",
    "onboarding_status",
    "finish_onboarding",
    "first_task",
    "open_key_page",
    "update_status",
    "check_for_updates",
    "set_beta_updates",
    "install_update",
];

fn main() {
    #[cfg(feature = "native")]
    link_corral_native();
    #[cfg(feature = "native")]
    compile_corral_shader();
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri-build failed");
}

#[cfg(feature = "native")]
fn link_corral_native() {
    // Build scripts run on the host; the target is what matters for linking.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    // Shortcuts' metadata step (Spike S7) reads which Apple frameworks the app links from the
    // linker's record, as Xcode's build does; without it the step finds no App Intents. The
    // linker doesn't make the folder.
    let record = "../../../native/CorralNative/.build/appintents";
    match std::fs::create_dir_all(record).and_then(|()| std::fs::canonicalize(record)) {
        Ok(dir) => println!(
            "cargo:rustc-link-arg-bins=-Wl,-dependency_info,{}",
            dir.join("Corral.dependency_info.dat").display()
        ),
        Err(e) => println!(
            "cargo:warning=couldn't make {record} ({e}), so Shortcuts won't find Corral's actions"
        ),
    }
    // Must match `platforms: [.macOS(.v26)]` in Package.swift and `minimumSystemVersion`.
    swift_rs::SwiftLinker::new("26.0")
        .with_package("CorralNative", "../../../native/CorralNative")
        .link();
    // The Swift runtime ships in the OS on macOS 26; resolve it there.
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    println!("cargo:rerun-if-changed=../../../native/CorralNative/Sources");
    println!("cargo:rerun-if-changed=../../../native/CorralNative/Package.swift");
}

/// Compiles `CorralGlass.metal` into `CorralGlass.metallib` beside the binary, where
/// `CorralShaders` looks first: `swift build` (what swift-rs runs) doesn't compile Metal
/// (ADR-001, pitfall 2). Without the Metal toolchain the build goes on with a warning saying how
/// to install it, and the corral draws plain glass: a missing shader is cosmetic.
#[cfg(feature = "native")]
fn compile_corral_shader() {
    use std::path::PathBuf;
    use std::process::Command;

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let source = "../../../native/CorralNative/Sources/CorralNative/Corral/CorralGlass.metal";
    println!("cargo:rerun-if-changed={source}");
    let Some(out) = std::env::var_os("OUT_DIR").map(PathBuf::from) else {
        println!("cargo:warning=no OUT_DIR, so the corral's shader wasn't compiled (plain glass)");
        return;
    };
    let air = out.join("CorralGlass.air");
    let metallib = out.join("CorralGlass.metallib");
    let ran = |args: &[&std::ffi::OsStr]| {
        Command::new("xcrun")
            .args(args)
            .status()
            .is_ok_and(|status| status.success())
    };
    let compiled = ran(&[
        "-sdk".as_ref(),
        "macosx".as_ref(),
        "metal".as_ref(),
        "-c".as_ref(),
        source.as_ref(),
        "-o".as_ref(),
        air.as_os_str(),
    ]) && ran(&[
        "-sdk".as_ref(),
        "macosx".as_ref(),
        "metallib".as_ref(),
        air.as_os_str(),
        "-o".as_ref(),
        metallib.as_os_str(),
    ]);
    if !compiled {
        println!(
            "cargo:warning=the corral's shader didn't compile, so it draws plain glass. Install the Metal toolchain with: xcodebuild -downloadComponent MetalToolchain"
        );
        return;
    }
    // OUT_DIR is target/<profile>/build/<crate>-<hash>/out; the binary is in target/<profile>.
    let Some(profile) = out.ancestors().nth(3) else {
        println!(
            "cargo:warning=couldn't find the binary's folder, so the corral draws plain glass"
        );
        return;
    };
    if let Err(e) = std::fs::copy(&metallib, profile.join("CorralGlass.metallib")) {
        println!(
            "cargo:warning=couldn't put the corral's shader beside the binary ({e}), so it draws plain glass"
        );
    }
}
