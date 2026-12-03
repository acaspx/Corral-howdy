//! TP-IPC-05: the main window's capability grants only what the current UI uses (security model T10).
//!
//! The list below is the whole grant. The main window may read, identify, connect (check and save) and
//! remove provider keys, see and switch the provider-side tools the core offers, read runs'
//! traces, choose which agents the corral shows and whether its order stays fixed, and sign in to
//! a ChatGPT plan (ADR-017: start, cancel, sign out, see the status, and open Manage usage at its
//! one fixed URL), and see, add and remove Claude Code's adapter (TP-ACP-16); the tray
//! and menus are built in Rust, which capabilities don't gate. Adding a
//! permission means adding it here and in `capabilities/default.json` in the same PR, with the
//! feature that needs it; both are reviewed by the code owner. Never add a bundle such as
//! `core:default`.
const MAIN_WINDOW_PERMISSIONS: &[&str] = &[
    "allow-provider-key-status",
    "allow-identify-provider-key",
    "allow-connect-provider-key",
    "allow-remove-provider-key",
    "allow-provider-tools",
    "allow-set-provider-tool",
    "allow-recent-runs",
    "allow-run-trace",
    "allow-corral-settings",
    "allow-set-corral-shown",
    "allow-set-keep-order-fixed",
    "allow-take-open-run",
    "allow-agent-policies",
    "allow-save-agent-policy",
    "allow-agent-editor",
    "allow-save-agent",
    "allow-chatgpt-status",
    "allow-chatgpt-sign-in",
    "allow-chatgpt-cancel-sign-in",
    "allow-chatgpt-sign-out",
    "allow-chatgpt-welcomed",
    "allow-open-manage-usage",
    "allow-claude-code-status",
    "allow-add-claude-code",
    "allow-remove-claude-code",
    "allow-mcp-servers",
    "allow-add-mcp-server",
    "allow-remove-mcp-server",
    "allow-approve-mcp-server",
    "allow-set-mcp-tool-rule",
    "allow-set-mcp-trusted",
    "allow-add-mcp-remote",
    "allow-sign-in-mcp-remote",
    "allow-sign-out-mcp-remote",
    "allow-custom-agents",
    "allow-choose-agent-manifest",
    "allow-import-agent-manifest",
    "allow-remove-custom-agent",
    "allow-onboarding-status",
    "allow-finish-onboarding",
    "allow-first-task",
    "allow-open-key-page",
    "allow-update-status",
    "allow-check-for-updates",
    "allow-set-beta-updates",
    "allow-install-update",
];

fn main_window_capability() -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities/default.json");
    let text = std::fs::read_to_string(path).expect("read capabilities/default.json");
    serde_json::from_str(&text).expect("capabilities/default.json is valid JSON")
}

#[test]
fn tp_ipc_05_main_window_capability_lists_only_what_the_ui_uses() {
    let cap = main_window_capability();
    assert_eq!(
        cap["windows"],
        serde_json::json!(["main"]),
        "this capability is for the main window only"
    );

    let granted: Vec<String> = cap["permissions"]
        .as_array()
        .expect("permissions is a list")
        .iter()
        // A permission is a string, or an object with an identifier when it carries a scope.
        .map(|p| {
            p.as_str()
                .or_else(|| p["identifier"].as_str())
                .unwrap_or("<unnamed>")
                .to_string()
        })
        .collect();

    for p in &granted {
        assert!(
            !p.ends_with(":default") && !p.contains('*'),
            "`{p}` is a bundle or wildcard; grant the single permissions a feature needs"
        );
    }
    assert_eq!(
        granted, MAIN_WINDOW_PERMISSIONS,
        "the main window's grant changed"
    );
}

/// The commands `lib.rs` registers with `generate_handler!`, by name.
fn registered_commands() -> Vec<String> {
    let lib = include_str!("../src/lib.rs");
    let start = lib
        .find("generate_handler![")
        .expect("lib.rs registers its commands with generate_handler!");
    let rest = &lib[start + "generate_handler![".len()..];
    let end = rest.find(']').expect("the handler list ends");
    rest[..end]
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| entry.rsplit("::").next().unwrap_or(entry).to_owned())
        .collect()
}

/// The commands `build.rs` declares, each of which becomes an `allow-<command>` permission.
fn declared_commands() -> Vec<String> {
    let build = include_str!("../build.rs");
    let start = build
        .find("const COMMANDS: &[&str] = &[")
        .expect("build.rs declares COMMANDS");
    let rest = &build[start..];
    let end = rest.find("];").expect("the COMMANDS list ends");
    rest[..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[test]
fn tp_ipc_05_every_registered_command_is_declared_and_granted() {
    // A command registered but not declared and granted is refused at run time ("not allowed.
    // Command not found"), which no unit test of the command itself can see.
    let mut registered = registered_commands();
    let mut declared = declared_commands();
    registered.sort();
    declared.sort();
    assert_eq!(
        registered, declared,
        "lib.rs's generate_handler! and build.rs's COMMANDS must list the same commands"
    );
    for command in &registered {
        let permission = format!("allow-{}", command.replace('_', "-"));
        assert!(
            MAIN_WINDOW_PERMISSIONS.contains(&permission.as_str()),
            "{command} is registered but the main window isn't granted {permission}"
        );
    }
}
