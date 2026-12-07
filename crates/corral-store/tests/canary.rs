//! TP-SEC-01: no key reaches the disk through the event store (security model T6; security review
//! 2026-12-03, open item 2). Events carry what providers, agents and tools say, and any of that
//! could repeat a key. Canary keys in every provider's shape go into every kind of text an event
//! holds; afterwards the database and its WAL and shared-memory files hold none of them, the
//! events read back redacted, and the run's hash chain still verifies, so the store and the
//! exported traces it feeds are both clean. The adapters never put a key in an event to begin
//! with (the contract suite's "no key in the log" check); this is the net under that.

use corral_core::domain::ActionClass;
use corral_core::event::{
    Event, EventBody, FailureReason, ModelDelta, RunFailed, ToolRequested, ToolResult,
};
use corral_core::ids::{RunId, SpanId, ToolCallId};
use corral_core::redact::REDACTED;
use corral_store::{Integrity, Store};
use serde_json::json;
use std::path::PathBuf;

// Made-up keys in each provider's shape; none is real.
const CANARIES: [&str; 5] = [
    "xai-CanaryStoreQ7v2LmN9pRt4sWx8yZa3bCd", // gitleaks:allow
    "sk-proj-CanaryStoreQ7v2LmN9pRt4sWx8yZ",  // gitleaks:allow
    "sk-ant-api03-CanaryStoreQ7v2LmN9pRt4s-Wq9z", // gitleaks:allow
    "mma-CanaryStoreQ7v2LmN9pRt4sWx8yZa3bCd", // gitleaks:allow
    "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJjYW5hcnkifQ.CanaryStoreQ7v2LmN9pRt", // gitleaks:allow
];

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("corral-canary-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir); // A leftover from an earlier run, if any.
    std::fs::create_dir_all(&dir).expect("test folder");
    dir
}

fn event(seq: u64, body: EventBody) -> Event {
    Event {
        run_id: RunId::from("canary-run"),
        seq,
        ts: 1_000 + seq,
        span_id: SpanId::from(format!("span-{seq}").as_str()),
        parent_span_id: None,
        body,
    }
}

#[test]
fn tp_sec_01_no_key_reaches_the_disk_through_the_event_store() {
    let dir = folder();
    let path = dir.join("corral.db");
    let all = CANARIES.join(" ");
    let events = [
        event(
            1,
            EventBody::ModelDelta(ModelDelta {
                text: format!("Your keys are {all}"),
            }),
        ),
        event(
            2,
            EventBody::ToolRequested(ToolRequested {
                tool_call_id: ToolCallId::from("call-1"),
                tool: "web.post".into(),
                action_class: ActionClass::NetWrite,
                args: json!({ "url": "https://example.com", "body": all, "headers": { "Authorization": format!("Bearer {}", CANARIES[0]) } }),
            }),
        ),
        event(
            3,
            EventBody::ToolResult(ToolResult {
                tool_call_id: ToolCallId::from("call-1"),
                ok: false,
                output: json!({ "error": format!("Incorrect API key provided: {}", CANARIES[1]), "echo": [CANARIES[2], CANARIES[3]] }),
            }),
        ),
        event(
            4,
            EventBody::RunFailed(RunFailed {
                reason: FailureReason::Provider,
                message: format!("401 from the provider: {all}"),
            }),
        ),
    ];
    {
        let store = Store::open(&path).expect("open");
        for e in &events {
            store.append(e).expect("append");
        }
        // Read back before closing, while the WAL still holds the writes.
        let back = store.read_run(&RunId::from("canary-run")).expect("read");
        let text = serde_json::to_string(
            &back
                .iter()
                .map(|e| e.to_json().expect("json"))
                .collect::<Vec<_>>(),
        )
        .expect("json");
        for canary in CANARIES {
            assert!(!text.contains(canary), "{canary} read back from the store");
        }
        assert!(
            text.contains(REDACTED),
            "the redaction marker shows where a key was"
        );
        scan(&dir);
    }
    scan(&dir);
    let reopened = Store::open(&path).expect("reopen");
    assert_eq!(
        reopened.integrity(),
        &Integrity::Verified,
        "redacted events still chain"
    );
    let _ = std::fs::remove_dir_all(&dir); // Best effort: a leftover folder doesn't change the result.
}

/// Every byte of every file in `dir` (the database, its WAL and shared memory) has no canary.
fn scan(dir: &std::path::Path) {
    let mut files = 0;
    for entry in std::fs::read_dir(dir).expect("list") {
        let path = entry.expect("entry").path();
        let bytes = std::fs::read(&path).expect("read");
        files += 1;
        for canary in CANARIES {
            assert!(
                !bytes.windows(canary.len()).any(|w| w == canary.as_bytes()),
                "{canary} is on disk in {}",
                path.display()
            );
        }
    }
    assert!(files >= 1, "nothing was written");
}
