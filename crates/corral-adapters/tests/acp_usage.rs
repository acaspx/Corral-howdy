//! What an ACP agent spent (TP-ACP-17; ADR-017). Claude Code's adapter reports its session's
//! running cost (`usage_update`, in USD) and each turn's tokens (the prompt response's `usage`).
//! When the run ends, the driver logs one `usage.reported` with the turn's tokens, cache included,
//! and the latest running cost, so the spend shows on the agent's card and counts toward its month.
//! Cost counts only for an agent that bills by the token (`with_reported_cost`: Claude Code on a
//! key); one on a subscription reports tokens alone. It arrives when a task ends, so Corral can't
//! stop a task partway on spend: the key's own limit is the backstop.
#![cfg(all(unix, feature = "test-support"))]

use corral_adapters::acp::{AcpDriver, AgentCommand, ClaudeCode, sha256_file};
use corral_adapters::catalog::AgentRouter;
use corral_core::clock::ManualClock;
use corral_core::event::{Event, EventBody, UsageReported};
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    EventLog, LogError, RunDriver, RunRequest, Supervisor, SupervisorConfig,
};
use corral_secrets::{MemoryStore, Provider, Secret, SecretStore};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A made-up key, never a real one.
const TEST_KEY: &str = "sk-ant-corral-fake-key-0001"; // gitleaks:allow

#[derive(Default)]
struct MemLog(Mutex<Vec<Event>>);

impl EventLog for MemLog {
    fn append(&self, event: &Event) -> Result<(), LogError> {
        self.0.lock().expect("log").push(event.clone());
        Ok(())
    }
}

fn fake() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_corral-fake-acp-agent"))
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("corral-acp-usage-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("folder");
    std::fs::canonicalize(&dir).expect("canonical")
}

fn command(name: &str) -> AgentCommand {
    AgentCommand {
        program: fake(),
        args: Vec::new(),
        cwd: folder(name),
        mapped: Vec::new(),
    }
}

/// The events of one run of `prompt` through `driver`.
async fn run(driver: AcpDriver, prompt: &str) -> Vec<EventBody> {
    let agent = AgentId::from("agent");
    let driver: Arc<dyn RunDriver> = Arc::new(driver);
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::new(
        SupervisorConfig::default(),
        Arc::new(AgentRouter::new(HashMap::from([(agent.clone(), driver)]))),
        log.clone(),
        Arc::new(ManualClock::at(1_000)),
    );
    sup.deploy(RunRequest {
        run_id: RunId::from("r1"),
        agent_id: agent,
        session_id: SessionId::from("s1"),
        prompt: prompt.into(),
    })
    .expect("deploy");
    tokio::time::timeout(Duration::from_secs(20), sup.wait_idle())
        .await
        .expect("the run ends");
    let bodies = log
        .0
        .lock()
        .expect("log")
        .iter()
        .map(|e| e.body.clone())
        .collect();
    bodies
}

fn usage(bodies: &[EventBody]) -> Vec<UsageReported> {
    bodies
        .iter()
        .filter_map(|b| {
            if let EventBody::UsageReported(u) = b {
                Some(u.clone())
            } else {
                None
            }
        })
        .collect()
}

fn completed_last(bodies: &[EventBody]) -> bool {
    matches!(bodies.last(), Some(EventBody::RunCompleted(_)))
}

#[tokio::test]
async fn tp_acp_17_a_turns_tokens_and_cost_are_reported_once_before_it_completes() {
    let bodies = run(
        AcpDriver::new(command("spend")).with_reported_cost(),
        "spend",
    )
    .await;
    assert_eq!(
        usage(&bodies),
        [UsageReported {
            input_tokens: 1_350,
            output_tokens: 200,
            cost_micro_usd: 12_300,
        }],
        "input counts the cache reads and writes; $0.0123 is 12,300 micro-USD"
    );
    assert!(completed_last(&bodies));
}

#[tokio::test]
async fn tp_acp_17_the_cost_is_the_latest_running_total_not_a_sum() {
    let bodies = run(
        AcpDriver::new(command("twice")).with_reported_cost(),
        "spendtwice",
    )
    .await;
    assert_eq!(usage(&bodies)[0].cost_micro_usd, 20_000);
}

#[tokio::test]
async fn tp_acp_17_an_agent_on_a_subscription_reports_tokens_without_a_cost() {
    let bodies = run(AcpDriver::new(command("plan")), "spend").await;
    let reported = usage(&bodies);
    assert_eq!(reported.len(), 1);
    assert_eq!(reported[0].input_tokens, 1_350);
    assert_eq!(reported[0].cost_micro_usd, 0);
}

#[tokio::test]
async fn tp_acp_17_a_cost_in_another_currency_isnt_counted() {
    let bodies = run(
        AcpDriver::new(command("eur")).with_reported_cost(),
        "spendeur",
    )
    .await;
    assert_eq!(usage(&bodies)[0].cost_micro_usd, 0);
}

#[tokio::test]
async fn tp_acp_17_a_turn_that_reports_nothing_logs_no_usage() {
    let bodies = run(
        AcpDriver::new(command("quiet")).with_reported_cost(),
        "hello",
    )
    .await;
    assert!(usage(&bodies).is_empty());
    assert!(completed_last(&bodies));
}

#[tokio::test]
async fn tp_acp_17_claude_code_counts_what_it_spends() {
    let keys = MemoryStore::default();
    keys.set(Provider::Anthropic, &Secret::new(TEST_KEY).expect("key"))
        .expect("set");
    let launch = ClaudeCode {
        program: fake(),
        sha256: sha256_file(&fake()).expect("hash"),
        cwd: folder("claude-code"),
        config_dir: folder("claude-code-config"),
    };
    let keys: Arc<dyn SecretStore> = Arc::new(keys);
    let bodies = run(launch.driver(keys), "spend").await;
    assert_eq!(usage(&bodies)[0].cost_micro_usd, 12_300);
}
