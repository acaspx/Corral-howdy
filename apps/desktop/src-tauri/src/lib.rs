//! Corral's Tauri shell (M0 skeleton): a main window and a menu-bar icon.
//!
//! This crate stays thin by rule (`AGENTS.md` rule 3): windows, tray, hotkeys and IPC wiring only.
//! Lifecycle, policy and budget decisions live in `corral-core` / `corral-policy`. The liquid-glass
//! corral itself is native Swift (`native/CorralNative`), linked over a C ABI (ADR-001).

// The bridge to CorralNative (ADR-001). `bridge` is the pure wire contract, `corral_state` what
// the corral shows and `prompt_bar_feed` the prompt bar's glue, all built and tested on every
// platform (the journeys drive them, Spike S2); `native` (the FFI) and `surface` only build on
// macOS with `--features native`.
pub mod bridge;
pub mod corral_state;
#[cfg(all(target_os = "macos", feature = "native"))]
#[allow(unsafe_code)] // the C ABI; see the module docs and docs/adr/001-stack.md
pub mod native;
pub mod prompt_bar_feed;
#[cfg(all(target_os = "macos", feature = "native"))]
pub mod surface;
#[cfg(any(test, all(target_os = "macos", feature = "native")))]
pub mod touch_id;

pub mod agent_editor;
pub mod agent_manifests;
pub mod agent_names;
pub mod agent_policies;
pub mod agent_settings;
pub mod agent_tools;
pub mod bindings;
pub mod chatgpt_signin;
pub mod claude_code;
pub mod corral_order;
pub mod corral_settings;
pub mod custom_agents;
#[cfg(feature = "e2e")]
pub mod e2e;
pub mod keys;
pub mod linked;
pub mod logos;
pub mod manifest_import;
pub mod mcp_servers;
pub mod navigation;
pub mod onboarding;
pub mod provider_tools;
pub mod traces;
pub mod updates;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

const MENU_SHOW: &str = "show";
const MENU_QUIT: &str = "quit";

/// App-level events the shell reacts to, kept free of Tauri types so the decisions can be tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellEvent {
    /// The user closed the main window (red button or Command-W).
    MainWindowCloseRequested,
    /// The app is about to exit: Quit in the menu bar or app menu, Command-Q, logout or shutdown.
    ExitRequested,
    /// The Dock icon was clicked while the app was running (macOS "reopen"). Only macOS sends
    /// it; the tests still cover it on every platform.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Reopen { has_visible_windows: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellAction {
    HideMainWindow,
    AllowExit,
    ShowMainWindow,
    Nothing,
}

/// Corral supervises running agents, so closing its window must not quit it: the window hides and
/// the menu-bar icon stays. Because the window is hidden rather than destroyed, the app never runs
/// out of windows, so every exit request is a real quit and is always allowed. Preventing exits
/// here would risk blocking Command-Q, logout and shutdown.
fn decide(event: ShellEvent) -> ShellAction {
    match event {
        ShellEvent::MainWindowCloseRequested => ShellAction::HideMainWindow,
        ShellEvent::ExitRequested => ShellAction::AllowExit,
        ShellEvent::Reopen {
            has_visible_windows: false,
        } => ShellAction::ShowMainWindow,
        ShellEvent::Reopen {
            has_visible_windows: true,
        } => ShellAction::Nothing,
    }
}

pub(crate) fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // Best effort: if the window can't be shown, the tray stays usable and nothing is lost.
        // There is no safer fallback to report to.
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The e2e build's ChatGPT plan: signed out, in memory, offline.
#[cfg(feature = "e2e")]
fn chatgpt_plan() -> Result<corral_adapters::chatgpt::ChatGptPlan, String> {
    Ok(e2e::plan())
}

/// The ChatGPT plan: tokens in the login Keychain on macOS (in memory elsewhere; Corral only
/// ships on macOS), reaching OpenAI over HTTPS.
#[cfg(not(feature = "e2e"))]
fn chatgpt_plan() -> Result<corral_adapters::chatgpt::ChatGptPlan, String> {
    #[cfg(target_os = "macos")]
    let store: std::sync::Arc<dyn corral_secrets::PlanStore> =
        std::sync::Arc::new(corral_secrets::KeychainStore::corral());
    #[cfg(not(target_os = "macos"))]
    let store: std::sync::Arc<dyn corral_secrets::PlanStore> =
        std::sync::Arc::new(corral_secrets::MemoryPlanStore::default());
    let http = corral_adapters::transport::ReqwestTransport::new()
        .map_err(|e| format!("no HTTPS client for ChatGPT: {e}"))?;
    Ok(corral_adapters::chatgpt::ChatGptPlan::new(
        store,
        std::sync::Arc::new(http),
        std::sync::Arc::new(corral_core::clock::SystemClock),
    ))
}

/// Where MCP servers' secrets are kept: the login Keychain on macOS (memory elsewhere: Corral only
/// ships on macOS).
fn mcp_secrets() -> std::sync::Arc<dyn corral_secrets::McpSecrets> {
    #[cfg(all(target_os = "macos", not(feature = "e2e")))]
    let secrets: std::sync::Arc<dyn corral_secrets::McpSecrets> =
        std::sync::Arc::new(corral_secrets::KeychainStore::corral());
    #[cfg(not(all(target_os = "macos", not(feature = "e2e"))))]
    let secrets: std::sync::Arc<dyn corral_secrets::McpSecrets> =
        std::sync::Arc::new(corral_secrets::MemoryMcpSecrets::default());
    secrets
}

/// Each agent's MCP servers (M5 item 6): their lists in `<data>/mcp-servers`, their secrets read
/// from `secrets` ([`mcp_secrets`]) at launch, and Corral's own environment, scrubbed, passed on.
fn mcp_servers(
    data: &std::path::Path,
    secrets: std::sync::Arc<dyn corral_secrets::McpSecrets>,
) -> mcp_servers::McpServers {
    use std::sync::Arc;
    let reader = Arc::clone(&secrets);
    let lookup: corral_tools::mcp::SecretLookup =
        Arc::new(move |item: &str| match reader.get_mcp(item) {
            Ok(Some(secret)) => Ok(secret.expose().to_owned()),
            Ok(None) => Err(format!("there's no Keychain item for {item}")),
            Err(e) => Err(e.to_string()),
        });
    // The app is its own reaper: if Corral is force-quit or crashes, each local server and
    // everything it started are taken down (T26, TP-MCP-101). Without one, they don't start.
    let mut connector =
        corral_tools::mcp::ProcessConnector::new(lookup, std::env::vars().collect())
            .with_reaper(corral_tools::child::Reaper::this_executable());
    // Signed-in remote servers' tokens are read from, and refreshed into, the Keychain.
    match corral_tools::mcp::ReqwestHttp::new() {
        Ok(fetch) => {
            connector = connector.with_oauth(
                Arc::new(mcp_servers::KeychainSignIns::new(Arc::clone(&secrets))),
                Arc::new(fetch),
            );
        }
        Err(e) => eprintln!("corral: no HTTPS client, so signed-in MCP servers won't connect: {e}"),
    }
    mcp_servers::McpServers::new(
        corral_tools::mcp::Hub::new(Arc::new(connector)),
        data.join("mcp-servers"),
    )
    .with_secrets(secrets)
}

/// Each MCP server runs in its own process group, so it would outlive Corral: kill them all.
fn kill_mcp_servers(app: &AppHandle) {
    if let Some(servers) = app.try_state::<std::sync::Arc<mcp_servers::McpServers>>() {
        servers.hub().kill_all();
    }
}

/// Builds and runs the app.
pub fn run() {
    // The e2e build keeps keys in memory and accepts any key (src/e2e.rs).
    #[cfg(feature = "e2e")]
    let (keys, checker) = {
        e2e::announce();
        (e2e::keys(), e2e::key_checker())
    };
    #[cfg(not(feature = "e2e"))]
    let (keys, checker) = (keys::Keys::system(), keys::KeyChecker::system());
    let app = tauri::Builder::default()
        // The Open panel for an agent manifest, opened from Rust only (`manifest_import`): the
        // window is granted none of the plugin's commands.
        .plugin(tauri_plugin_dialog::init())
        // The updater checks each archive against the public key in tauri.conf.json before
        // installing it. The window can't call its commands: no capability grants them.
        .plugin(tauri_plugin_updater::Builder::new().build())
        // The window loads only Corral's own pages (TP-IPC-04).
        .plugin(navigation::guard())
        .manage(keys)
        .manage(checker)
        .invoke_handler(tauri::generate_handler![
            keys::provider_key_status,
            keys::identify_provider_key,
            keys::connect_provider_key,
            keys::remove_provider_key,
            provider_tools::provider_tools,
            provider_tools::set_provider_tool,
            traces::recent_runs,
            traces::run_trace,
            traces::take_open_run,
            corral_settings::corral_settings,
            corral_settings::set_corral_shown,
            corral_settings::set_keep_order_fixed,
            agent_policies::agent_policies,
            agent_policies::save_agent_policy,
            agent_editor::agent_editor,
            agent_editor::save_agent,
            chatgpt_signin::chatgpt_status,
            chatgpt_signin::chatgpt_sign_in,
            chatgpt_signin::chatgpt_cancel_sign_in,
            chatgpt_signin::chatgpt_sign_out,
            chatgpt_signin::chatgpt_welcomed,
            chatgpt_signin::open_manage_usage,
            claude_code::claude_code_status,
            claude_code::add_claude_code,
            claude_code::remove_claude_code,
            mcp_servers::mcp_servers,
            mcp_servers::add_mcp_server,
            mcp_servers::add_mcp_remote,
            mcp_servers::sign_in_mcp_remote,
            mcp_servers::sign_out_mcp_remote,
            mcp_servers::remove_mcp_server,
            mcp_servers::approve_mcp_server,
            mcp_servers::set_mcp_tool_rule,
            mcp_servers::set_mcp_trusted,
            manifest_import::custom_agents,
            manifest_import::choose_agent_manifest,
            manifest_import::import_agent_manifest,
            manifest_import::remove_custom_agent,
            onboarding::onboarding_status,
            onboarding::finish_onboarding,
            onboarding::first_task,
            onboarding::open_key_page,
            updates::update_status,
            updates::check_for_updates,
            updates::set_beta_updates,
            updates::install_update,
        ])
        .setup(|app| {
            let show = MenuItem::with_id(app, MENU_SHOW, "Show Corral", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, MENU_QUIT, "Quit Corral", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or("Corral: no app icon configured in tauri.conf.json")?;

            TrayIconBuilder::with_id("corral")
                // Drawn from its alpha alone, so macOS colours it for a light or dark menu bar.
                .icon_templated(icon)
                .tooltip("Corral")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    MENU_SHOW => show_main_window(app),
                    MENU_QUIT => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            let data = app.path().app_data_dir()?;
            // Each agent's model, monthly cap and name (TP-AED-04, TP-ANM-03).
            let settings = agent_settings::AgentSettings::new(data.join("agents"));
            let (names, problems) = agent_names::AgentNames::load(&settings);
            for problem in problems {
                eprintln!("corral: {problem}");
            }
            // The agent editor, which the corral gives its ledger once it's running. Without a
            // home folder it can't check that a renamed agent's folder is free, so renames wait.
            let home = match app.path().home_dir() {
                Ok(home) => Some(home),
                Err(e) => {
                    eprintln!("corral: no home folder, so agents can't be renamed: {e}");
                    None
                }
            };
            // The imported agents (M5 item 5), each in `<data>/agents/custom-<name>`. A rename in
            // the agent editor can't take one of their names (TP-AED-09).
            let secrets = mcp_secrets();
            let manifests = std::sync::Arc::new(agent_manifests::AgentManifests::new(
                data.join("agents"),
                std::sync::Arc::clone(&secrets),
            ));
            let imported = std::sync::Arc::clone(&manifests);
            app.manage(std::sync::Arc::new(
                agent_editor::AgentEditor::open(settings.clone(), names.clone(), home)
                    .with_imported(std::sync::Arc::new(move || {
                        imported.list().map(|agents| {
                            agents
                                .into_iter()
                                .map(|agent| agent.manifest.name.as_str().to_owned())
                                .collect()
                        })
                    })),
            ));
            app.manage(manifests);
            app.manage(settings);
            app.manage(names.clone());
            // Which provider-side tools the user turned on, for the window and the agents.
            app.manage(std::sync::Arc::new(
                provider_tools::ProviderTools::open(data.join("provider-tools.json"))
                    .named(names.clone()),
            ));
            // Each agent's policy, for the policy editor and the agents' next runs.
            app.manage(
                agent_policies::PolicyEditor::open(data.join("policies")).named(names.clone()),
            );
            // The trace viewer reads the event store once the corral opens it.
            app.manage(std::sync::Arc::new(traces::Traces::named(names)));
            app.manage(std::sync::Arc::new(
                corral_settings::CorralSettings::default(),
            ));
            // The ChatGPT plan's sign-in (ADR-017): its tokens in the Keychain, its host ID and
            // account file in the app's data folder.
            app.manage(std::sync::Arc::new(chatgpt_signin::ChatGptSignIn::new(
                std::sync::Arc::new(chatgpt_plan()?),
                chatgpt_signin::SignInFiles::new(data.join("chatgpt")),
                std::sync::Arc::new(chatgpt_signin::SystemBrowser),
            )));

            // Each agent's MCP servers; the corral starts them for its agents.
            app.manage(std::sync::Arc::new(mcp_servers(&data, secrets)));

            // Claude Code, if the user added its adapter (ADR-017, TP-ACP-16).
            let claude_code = claude_code::ClaudeCodeSetup::open(data.join("claude-code.json"));
            if let Some(problem) = claude_code.problem() {
                eprintln!("corral: {problem}; Claude Code isn't added this time");
            }
            app.manage(std::sync::Arc::new(claude_code));

            // Updates (M8 item 2): checked on launch and once a day; the corral attaches its
            // count of working agents when it opens, so an update never restarts Corral mid-task.
            let updates = std::sync::Arc::new(updates::Updates::open(
                data.join("updates.json"),
                &app.package_info().version.to_string(),
                updates::key_built_in(app.config()),
            ));
            updates::start_checking(app.handle().clone(), std::sync::Arc::clone(&updates));
            app.manage(updates);

            // Onboarding (M8 item 4): whether it's done; the corral attaches when it opens.
            app.manage(std::sync::Arc::new(onboarding::Onboarding::open(
                data.join("onboarding.json"),
            )));

            // The corral, wired to the core: Grok's drop deploys through the supervisor, and every
            // logged event updates the drops and their cards (SK-6).
            #[cfg(all(target_os = "macos", feature = "native"))]
            app.manage(surface::start(app.handle())?);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && decide(ShellEvent::MainWindowCloseRequested) == ShellAction::HideMainWindow
            {
                api.prevent_close();
                // Best effort: closing is already prevented, so a failed hide leaves the window up.
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("Corral failed to start");

    app.run(
        |#[cfg_attr(not(target_os = "macos"), allow(unused_variables))] app, event| match event {
            // Nothing to do: `decide` always allows a real exit (see its doc comment).
            RunEvent::ExitRequested { .. } => {
                debug_assert_eq!(decide(ShellEvent::ExitRequested), ShellAction::AllowExit);
            }
            #[cfg(all(target_os = "macos", feature = "native"))]
            RunEvent::Exit => {
                if let Err(e) = native::stop() {
                    eprintln!("corral: couldn't hide the corral on exit: {e}");
                }
                kill_mcp_servers(app);
            }
            #[cfg(not(all(target_os = "macos", feature = "native")))]
            RunEvent::Exit => kill_mcp_servers(app),
            #[cfg(target_os = "macos")]
            RunEvent::Reopen {
                has_visible_windows,
                ..
            } if decide(ShellEvent::Reopen {
                has_visible_windows,
            }) == ShellAction::ShowMainWindow =>
            {
                show_main_window(app);
            }
            _ => {}
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tp_shell_01_closing_the_last_window_keeps_corral_running() {
        // The window hides instead of closing, so the app keeps running in the menu bar.
        assert_eq!(
            decide(ShellEvent::MainWindowCloseRequested),
            ShellAction::HideMainWindow
        );
    }

    #[test]
    fn tp_shell_02_quit_from_the_menu_really_quits() {
        // The tray's Quit calls `app.exit(0)`, which arrives as an exit request.
        assert_eq!(decide(ShellEvent::ExitRequested), ShellAction::AllowExit);
    }

    #[test]
    fn tp_shell_04_command_q_quits() {
        // Command-Q and Quit in the app menu also end in an exit request (or a direct terminate).
        assert_eq!(decide(ShellEvent::ExitRequested), ShellAction::AllowExit);
    }

    #[test]
    fn tp_shell_05_logout_and_shutdown_are_never_blocked() {
        // The shell has no way to say "prevent" for any exit request.
        assert_ne!(decide(ShellEvent::ExitRequested), ShellAction::Nothing);
        assert_eq!(decide(ShellEvent::ExitRequested), ShellAction::AllowExit);
    }

    #[test]
    fn tp_shell_06_dock_click_reopens_the_hidden_window() {
        assert_eq!(
            decide(ShellEvent::Reopen {
                has_visible_windows: false
            }),
            ShellAction::ShowMainWindow
        );
        assert_eq!(
            decide(ShellEvent::Reopen {
                has_visible_windows: true
            }),
            ShellAction::Nothing
        );
    }

    #[test]
    fn tp_shell_03_csp_blocks_base_form_and_framing() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let csp = conf["app"]["security"]["csp"].as_str().unwrap();
        for directive in [
            "default-src 'self'",
            "object-src 'none'",
            "base-uri 'none'",
            "form-action 'none'",
            "frame-ancestors 'none'",
        ] {
            assert!(
                csp.contains(directive),
                "CSP is missing `{directive}`: {csp}"
            );
        }
    }
}
