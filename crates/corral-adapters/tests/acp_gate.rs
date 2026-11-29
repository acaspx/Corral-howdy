//! An ACP agent through Corral's gate (Spike S4 steps 3 and 4; TP-ACP-08, 09). Corral serves the
//! agent's file reads and writes, so they go through `ToolRunner`: the agent's policy, a
//! checkpoint when it asks, and the sandbox. A permission request is a gated call too, classed by
//! the agent's own kind for it, and is answered only with a one-time option. An approved edit
//! covers the one write it announced, to exactly that path (TP-POL-13); any other write asks.
#![cfg(all(unix, feature = "test-support"))]

use corral_adapters::acp::{AcpDriver, AgentCommand, permission_tools};
use corral_adapters::agent::ToolSetup;
use corral_adapters::catalog::AgentRouter;
use corral_core::clock::ManualClock;
use corral_core::domain::ActionClass;
use corral_core::event::{CheckpointOpened, Event, EventBody, PolicyDecision};
use corral_core::ids::{AgentId, RunId, SessionId};
use corral_core::supervisor::{
    EventLog, LogError, RunDriver, RunRequest, Supervisor, SupervisorConfig,
};
use corral_policy::{Approval, Policy, Profile, Scope};
use corral_tools::fs::{FsRead, FsWrite, Sandbox};
use corral_tools::{Answer, CheckpointDesk, ToolGateway};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Reads are allowed, writes and commands ask, anything unknown is denied.
const PROFILE: &str = r#"rules = [
  { class = "read.local", decision = "allow" },
  { class = "write.local", decision = "ask" },
  { class = "exec.shell", decision = "ask" },
]"#;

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
    desk: Arc<CheckpointDesk>,
    root: PathBuf,
    agent: AgentId,
}

fn world(name: &str) -> World {
    let root = std::env::temp_dir().join(format!("corral-acp-gate-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("root");
    let root = std::fs::canonicalize(&root).expect("canonical root");
    let sandbox = Arc::new(Sandbox::new([root.clone()]).expect("sandbox"));
    let mut gateway = ToolGateway::new();
    gateway
        .register(Arc::new(FsRead::new(sandbox.clone())))
        .expect("fs.read");
    gateway
        .register(Arc::new(FsWrite::new(sandbox)))
        .expect("fs.write");
    for tool in permission_tools() {
        gateway.register(tool).expect("permission tool");
    }
    let desk = Arc::new(CheckpointDesk::default());
    let n = Arc::new(AtomicU64::new(0));
    let setup = ToolSetup {
        policy: Policy::new(Profile::from_toml(PROFILE).expect("profile")),
        gateway: Arc::new(gateway),
        desk: desk.clone(),
        ids: Arc::new(move || format!("id-{}", n.fetch_add(1, Ordering::SeqCst) + 1)),
    };
    let command = AgentCommand {
        program: PathBuf::from(env!("CARGO_BIN_EXE_corral-fake-acp-agent")),
        args: Vec::new(),
        cwd: root.clone(),
        mapped: Vec::new(),
    };
    let agent = AgentId::from("claude-code");
    let driver: Arc<dyn RunDriver> = Arc::new(AcpDriver::new(command).with_tools(setup));
    let log = Arc::new(MemLog::default());
    let sup = Supervisor::new(
        SupervisorConfig::default(),
        Arc::new(AgentRouter::new(HashMap::from([(agent.clone(), driver)]))),
        log.clone(),
        Arc::new(ManualClock::at(1_000)),
    );
    World {
        sup,
        log,
        desk,
        root,
        agent,
    }
}

impl World {
    fn deploy(&self, prompt: &str) -> RunId {
        let run = RunId::from("r1");
        self.sup
            .deploy(RunRequest {
                run_id: run.clone(),
                agent_id: self.agent.clone(),
                session_id: SessionId::from("s1"),
                prompt: prompt.into(),
            })
            .expect("deploy");
        run
    }

    async fn done(&self) {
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

    /// What the agent said, all of it.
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

    /// The `n`th checkpoint (from 1), once it opens.
    async fn checkpoint(&self, n: usize) -> CheckpointOpened {
        for _ in 0..400 {
            let opened: Vec<CheckpointOpened> = self
                .bodies()
                .into_iter()
                .filter_map(|b| {
                    if let EventBody::CheckpointOpened(c) = b {
                        Some(c)
                    } else {
                        None
                    }
                })
                .collect();
            if let Some(c) = opened.get(n - 1) {
                return c.clone();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("checkpoint {n} never opened: {:?}", self.bodies())
    }

    fn approve(&self, c: &CheckpointOpened) {
        self.desk
            .answer(
                &c.checkpoint_id,
                Answer::Approve {
                    how: Approval::Click,
                    scope: Scope::Once,
                },
            )
            .expect("approve");
    }

    fn deny(&self, c: &CheckpointOpened) {
        self.desk
            .answer(&c.checkpoint_id, Answer::Deny { note: None })
            .expect("deny");
    }

    /// The tools requested, in order, with their classes.
    fn requested(&self) -> Vec<(String, ActionClass)> {
        self.bodies()
            .into_iter()
            .filter_map(|b| {
                if let EventBody::ToolRequested(t) = b {
                    Some((t.tool, t.action_class))
                } else {
                    None
                }
            })
            .collect()
    }

    fn decisions(&self) -> Vec<PolicyDecision> {
        self.bodies()
            .into_iter()
            .filter_map(|b| {
                if let EventBody::PolicyDecided(p) = b {
                    Some(p.decision)
                } else {
                    None
                }
            })
            .collect()
    }

    /// How many checkpoints opened.
    fn opened(&self) -> usize {
        self.bodies()
            .iter()
            .filter(|b| matches!(b, EventBody::CheckpointOpened(_)))
            .count()
    }

    fn path(&self, name: &str) -> String {
        self.root.join(name).to_str().expect("utf-8").to_owned()
    }
}

#[tokio::test]
async fn tp_acp_08_a_read_goes_through_the_gate_and_gets_the_whole_file() {
    let w = world("read");
    let big = "line\n".repeat(5_000); // 25 KB: past the 16 KB a model would get
    std::fs::write(w.root.join("notes.md"), &big).expect("seed");
    w.deploy(&format!("read {}", w.path("notes.md")));
    w.done().await;
    assert_eq!(w.said(), big, "the agent got the whole file");
    assert_eq!(
        w.requested(),
        [("fs.read".to_owned(), ActionClass::ReadLocal)]
    );
    assert!(matches!(w.decisions().as_slice(), [PolicyDecision::Allow]));
}

#[tokio::test]
async fn tp_acp_08_a_read_can_ask_for_some_lines() {
    let w = world("readpart");
    std::fs::write(w.root.join("notes.md"), "one\ntwo\nthree\nfour\n").expect("seed");
    w.deploy(&format!("readpart {}", w.path("notes.md")));
    w.done().await;
    assert_eq!(w.said(), "two\nthree\n");
}

#[tokio::test]
async fn tp_acp_08_a_read_outside_the_agents_folder_is_refused() {
    let w = world("outside");
    w.deploy("read /etc/hosts");
    w.done().await;
    let said = w.said();
    assert!(said.starts_with("read failed:"), "{said}");
    assert!(
        !said.contains("localhost"),
        "nothing of the file reached the agent: {said}"
    );
}

#[tokio::test]
async fn tp_acp_09_an_approved_edit_is_allowed_once_and_its_write_doesnt_ask_again() {
    let w = world("write");
    let target = w.path("plan.md");
    w.deploy(&format!("write {target} hello"));
    let permission = w.checkpoint(1).await;
    assert!(
        permission.detail.contains("plan.md"),
        "the checkpoint shows the path: {}",
        permission.detail
    );
    w.approve(&permission);
    w.done().await;
    assert_eq!(
        w.said(),
        "picked once; wrote",
        "a one-time option, never \"always\""
    );
    assert_eq!(std::fs::read_to_string(&target).expect("written"), "hello");
    assert_eq!(
        w.requested(),
        [
            ("acp.edit".to_owned(), ActionClass::WriteLocal),
            ("fs.write".to_owned(), ActionClass::WriteLocal)
        ]
    );
    assert_eq!(w.opened(), 1, "one checkpoint for one edit");
}

#[tokio::test]
async fn tp_acp_09_a_denied_edit_is_rejected_and_nothing_is_written() {
    let w = world("deny");
    let target = w.path("plan.md");
    w.deploy(&format!("write {target} hello"));
    let permission = w.checkpoint(1).await;
    w.deny(&permission);
    w.done().await;
    assert_eq!(w.said(), "picked reject; ");
    assert!(!std::path::Path::new(&target).exists());
    assert_eq!(
        w.requested(),
        [("acp.edit".to_owned(), ActionClass::WriteLocal)]
    );
}

#[tokio::test]
async fn tp_acp_09_a_write_to_another_path_than_approved_asks_and_can_be_denied() {
    let w = world("sneak");
    let shown = w.path("plan.md");
    let other = w.path("other.md");
    w.deploy(&format!("sneak {shown} {other} hello"));
    w.approve(&w.checkpoint(1).await);
    let write = w.checkpoint(2).await;
    assert!(
        write.detail.contains("other.md"),
        "the write's checkpoint shows its own path: {}",
        write.detail
    );
    w.deny(&write);
    w.done().await;
    let said = w.said();
    assert!(said.starts_with("picked once; write failed:"), "{said}");
    assert!(!std::path::Path::new(&other).exists());
    assert!(!std::path::Path::new(&shown).exists());
}

#[tokio::test]
async fn tp_acp_09_an_approved_edit_covers_one_write_only() {
    let w = world("twice");
    let target = w.path("plan.md");
    w.deploy(&format!("twice {target} hello"));
    w.approve(&w.checkpoint(1).await);
    w.deny(&w.checkpoint(2).await);
    w.done().await;
    let said = w.said();
    assert!(
        said.starts_with("picked once; wrote; write failed:"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&target).expect("written"), "hello");
}

#[tokio::test]
async fn tp_acp_09_a_command_asks_as_a_shell_command() {
    let w = world("run");
    w.deploy("run rm -rf build");
    let permission = w.checkpoint(1).await;
    assert!(
        permission.detail.contains("rm -rf build"),
        "{}",
        permission.detail
    );
    w.deny(&permission);
    w.done().await;
    assert_eq!(w.said(), "picked reject");
    assert_eq!(
        w.requested(),
        [("acp.execute".to_owned(), ActionClass::ExecShell)]
    );
}

#[tokio::test]
async fn tp_acp_09_a_kind_corral_doesnt_know_is_denied_without_asking() {
    let w = world("think");
    w.deploy("think");
    w.done().await;
    assert_eq!(w.said(), "picked reject");
    assert!(matches!(
        w.decisions().as_slice(),
        [PolicyDecision::Deny { .. }]
    ));
}
