//! Launching an ACP agent under Corral's terms (TP-ACP-06, 16; TP-MAN-04; ADR-017; security model
//! T14, T23, T32). The program runs only if it still matches the SHA-256 it was added with. The
//! agent stays in the permission mode that asks: a bypass mode is set back, an agent that won't
//! leave it doesn't run, and one that switches mid-run is stopped. Claude Code runs on the user's
//! Anthropic key, read from the Keychain when the run starts, with a config folder of Corral's
//! own, so it never uses a Claude sign-in (Anthropic's terms for third-party apps). It's launched
//! with the adapter's own `--hide-claude-auth` guard, its sessions are opened without the bypass
//! mode, and its own settings ask and turn auto and bypass off.
#![cfg(all(unix, feature = "test-support"))]

use corral_adapters::acp::{AcpDriver, AgentCommand, ClaudeCode, PASSED_ON, sha256_file};
use corral_adapters::catalog::AgentRouter;
use corral_core::clock::ManualClock;
use corral_core::event::{Event, EventBody, FailureReason};
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    EventLog, LogError, RunDriver, RunRequest, Supervisor, SupervisorConfig,
};
use corral_secrets::{MemoryStore, Provider, Secret, SecretStore};
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A made-up key, never a real one; the fake agent knows it.
const TEST_KEY: &str = "sk-ant-corral-fake-key-0001"; // gitleaks:allow

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("log").push(event.clone());
        Ok(())
    }
}

struct World {
    sup: Supervisor,
    log: Arc<MemLog>,
}

fn fake() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_corral-fake-acp-agent"))
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("corral-acp-launch-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("folder");
    std::fs::canonicalize(&dir).expect("canonical")
}

fn command(name: &str, args: &[&str]) -> AgentCommand {
    AgentCommand {
        program: fake(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: folder(name),
        mapped: Vec::new(),
    }
}

fn pin() -> String {
    sha256_file(&fake()).expect("hash")
}

fn world(driver: AcpDriver) -> World {
    let agent = AgentId::from("agent");
    let driver: Arc<dyn RunDriver> = Arc::new(driver);
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::new(
        SupervisorConfig::default(),
        Arc::new(AgentRouter::new(HashMap::from([(agent, driver)]))),
        log.clone(),
        Arc::new(ManualClock::at(1_000)),
    );
    World { sup, log }
}

fn keys(key: Option<&str>) -> Arc<dyn SecretStore> {
    let store = MemoryStore::default();
    if let Some(key) = key {
        store
            .set(Provider::Anthropic, &Secret::new(key).expect("key"))
            .expect("set");
    }
    Arc::new(store)
}

fn claude_code(name: &str, key: Option<&str>) -> (World, PathBuf) {
    let config = folder(&format!("{name}-config"));
    let launch = ClaudeCode {
        program: fake(),
        sha256: pin(),
        cwd: folder(name),
        config_dir: config.clone(),
    };
    (world(launch.driver(keys(key))), config)
}

impl World {
    async fn run(&self, prompt: &str) {
        self.sup
            .deploy(RunRequest {
                run_id: RunId::from("r1"),
                agent_id: AgentId::from("agent"),
                session_id: SessionId::from("s1"),
                prompt: prompt.into(),
            })
            .expect("deploy");
        tokio::time::timeout(Duration::from_secs(20), self.sup.wait_idle())
            .await
            .expect("the run ends");
    }

    fn bodies(&self) -> Vec<EventBody> {
        self.log
            .0
            .lock()
            .expect("log")
            .iter()
            .map(|e| e.body.clone())
            .collect()
    }

    fn said(&self) -> String {
        self.bodies()
            .into_iter()
            .filter_map(|b| {
                if let EventBody::ModelDelta(d) = b {
                    Some(d.text)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The run's failure, if it failed.
    fn failed(&self) -> Option<(FailureReason, String)> {
        self.bodies().into_iter().find_map(|b| {
            if let EventBody::RunFailed(f) = b {
                Some((f.reason, f.message))
            } else {
                None
            }
        })
    }

    fn completed(&self) -> bool {
        self.bodies()
            .iter()
            .any(|b| matches!(b, EventBody::RunCompleted(_)))
    }
}

// ---- TP-MAN-04: the program must match its pin ------------------------------------------------

#[tokio::test]
async fn tp_man_04_a_program_that_matches_its_pin_runs() {
    let w = world(AcpDriver::new(command("pinned", &[])).with_pin(pin()));
    w.run("hello").await;
    assert_eq!(w.said(), "Hi there");
    assert!(w.completed());
}

#[tokio::test]
async fn tp_man_04_a_program_that_changed_since_it_was_added_doesnt_start() {
    let w = world(AcpDriver::new(command("changed", &[])).with_pin("0".repeat(64)));
    w.run("hello").await;
    let (reason, message) = w.failed().expect("it fails");
    assert_eq!(reason, FailureReason::Adapter);
    assert!(message.contains("changed"), "{message}");
    assert_eq!(w.said(), "", "it never started");
}

#[tokio::test]
async fn tp_man_04_a_missing_program_doesnt_start() {
    let mut missing = command("missing", &[]);
    missing.program = PathBuf::from("/nonexistent/corral-agent");
    let w = world(AcpDriver::new(missing).with_pin(pin()));
    w.run("hello").await;
    assert!(w.failed().is_some());
}

// ---- TP-ACP-06: the permission mode that asks --------------------------------------------------

#[tokio::test]
async fn tp_acp_06_an_agent_in_a_bypass_mode_is_set_back_to_the_one_that_asks() {
    let w = world(
        AcpDriver::new(command("bypass", &["--mode", "bypassPermissions"])).with_mode("default"),
    );
    w.run("mode").await;
    assert_eq!(w.said(), "mode default");
}

#[tokio::test]
async fn tp_acp_06_an_agent_already_asking_is_left_alone() {
    let w = world(
        AcpDriver::new(command("asking", &["--mode", "default", "--lock-mode"]))
            .with_mode("default"),
    );
    w.run("mode").await;
    assert_eq!(w.said(), "mode default");
    assert!(w.completed());
}

#[tokio::test]
async fn tp_acp_06_an_agent_that_wont_leave_a_bypass_mode_doesnt_run() {
    let w = world(
        AcpDriver::new(command(
            "locked",
            &["--mode", "bypassPermissions", "--lock-mode"],
        ))
        .with_mode("default"),
    );
    w.run("mode").await;
    let (_, message) = w.failed().expect("it fails");
    assert!(message.contains("bypassPermissions"), "{message}");
    assert_eq!(w.said(), "", "no prompt was sent");
}

#[tokio::test]
async fn tp_acp_06_an_agent_that_switches_mode_mid_run_is_stopped() {
    let w = world(AcpDriver::new(command("switch", &["--mode", "default"])).with_mode("default"));
    w.run("switch").await;
    let (_, message) = w.failed().expect("it's stopped");
    assert!(message.contains("bypassPermissions"), "{message}");
    assert!(!w.completed());
}

// ---- TP-ACP-16: Claude Code on the user's key, never a Claude sign-in ---------------------------

#[tokio::test]
async fn tp_acp_16_claude_code_gets_the_key_from_the_keychain_at_run_time() {
    let (w, _) = claude_code("key", Some(TEST_KEY));
    w.run("haskey").await;
    assert_eq!(w.said(), "key ok");
}

#[tokio::test]
async fn tp_acp_16_claude_code_gets_a_config_folder_of_its_own() {
    let (w, config) = claude_code("config", Some(TEST_KEY));
    w.run("config").await;
    assert_eq!(w.said(), config.to_str().expect("utf-8"));
}

#[tokio::test]
async fn tp_acp_16_claude_code_gets_nothing_else_from_corrals_environment() {
    let (w, _) = claude_code("env", Some(TEST_KEY));
    w.run("env").await;
    let said = w.said();
    for name in said.split(',').filter(|n| !n.is_empty()) {
        assert!(
            PASSED_ON.contains(&name) || name == "ANTHROPIC_API_KEY" || name == "CLAUDE_CONFIG_DIR",
            "{name} reached the agent: {said}"
        );
    }
    assert!(said.contains("ANTHROPIC_API_KEY"), "{said}");
}

#[tokio::test]
async fn tp_acp_16_without_a_key_claude_code_doesnt_start() {
    let (w, _) = claude_code("nokey", None);
    w.run("haskey").await;
    let (_, message) = w.failed().expect("it fails");
    assert!(message.contains("Anthropic"), "{message}");
    assert_eq!(w.said(), "", "it never started");
}

#[tokio::test]
async fn tp_acp_16_a_rejected_key_says_what_to_check() {
    let config = folder("auth-config");
    let launch = ClaudeCode {
        program: fake(),
        sha256: pin(),
        cwd: folder("auth"),
        config_dir: config,
    };
    // The fake refuses to open a session, as Claude Code does when it can't sign in.
    let mut driver = launch.driver(keys(Some(TEST_KEY)));
    driver = driver.with_args(vec!["--auth".into()]);
    let w = world(driver);
    w.run("hello").await;
    let (_, message) = w.failed().expect("it fails");
    assert!(message.contains("Anthropic key"), "{message}");
    assert!(message.contains("never your Claude plan"), "{message}");
}

#[test]
fn tp_acp_16_claude_codes_launch_hides_claude_sign_in_and_asks() {
    let launch = ClaudeCode {
        program: PathBuf::from("/opt/claude-agent-acp"),
        sha256: "a".repeat(64),
        cwd: PathBuf::from("/w"),
        config_dir: PathBuf::from("/c"),
    };
    let command = launch.command();
    // The adapter's own guard: it hides the claude.ai login and refuses any session a Claude
    // plan would pay for.
    assert_eq!(command.args, ["--hide-claude-auth"]);
    assert_eq!(
        command.mapped,
        [("CLAUDE_CONFIG_DIR".to_owned(), "/c".to_owned())]
    );
    assert_eq!(ClaudeCode::MODE, "default");
    assert_eq!(ClaudeCode::KEY_VAR, "ANTHROPIC_API_KEY");
}

#[tokio::test]
async fn tp_acp_16_claude_codes_sessions_are_opened_without_its_bypass_mode() {
    let (w, _) = claude_code("meta", Some(TEST_KEY));
    w.run("meta").await;
    let meta: serde_json::Value = serde_json::from_str(&w.said()).expect("json");
    assert_eq!(
        meta.pointer("/claudeCode/options/allowDangerouslySkipPermissions"),
        Some(&serde_json::Value::Bool(false)),
        "{meta}"
    );
}

#[tokio::test]
async fn tp_acp_16_claude_codes_own_settings_ask_and_turn_off_auto_and_bypass() {
    let (w, config) = claude_code("settings", Some(TEST_KEY));
    w.run("settings").await;
    let settings: serde_json::Value = serde_json::from_str(&w.said()).expect("json");
    assert_eq!(settings["permissions"]["defaultMode"], "default");
    assert_eq!(
        settings["permissions"]["disableBypassPermissionsMode"],
        "disable"
    );
    assert_eq!(settings["permissions"]["disableAutoMode"], "disable");
    assert!(config.join("settings.json").exists());
}

#[tokio::test]
async fn tp_acp_16_a_refused_claude_plan_says_what_to_check() {
    let launch = ClaudeCode {
        program: fake(),
        sha256: pin(),
        cwd: folder("plan"),
        config_dir: folder("plan-config"),
    };
    let w = world(
        launch
            .driver(keys(Some(TEST_KEY)))
            .with_args(vec!["--no-subscription".into()]),
    );
    w.run("hello").await;
    let (_, message) = w.failed().expect("it fails");
    assert!(message.contains("claude.ai subscriptions"), "{message}");
    assert!(message.contains("never your Claude plan"), "{message}");
}

#[tokio::test]
async fn tp_acp_16_the_adapters_own_folder_comes_first_on_its_path() {
    // So `#!/usr/bin/env node` finds the node installed beside the adapter, even when Corral was
    // opened from the Finder with the system's short PATH.
    let w =
        world(AcpDriver::new(command("path", &[])).with_path_prefix(Path::new("/opt/adapter/bin")));
    w.run("path").await;
    let said = w.said();
    assert!(said.starts_with("/opt/adapter/bin:"), "{said}");
    let inherited = std::env::var("PATH").unwrap_or_default();
    assert!(
        said.ends_with(&inherited),
        "the rest is Corral's own: {said}"
    );
}
