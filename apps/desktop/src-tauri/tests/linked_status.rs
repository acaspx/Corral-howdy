//! TP-LINK-07..08: a linked app's status, set by you (decided 2026-12-02), on the desktop side.
//! It's kept in Corral's folder as `linked-status.json`, sent to Swift with the linked apps
//! (`roster-linked-status-v1.json`) while it lasts, and set from the right-click menu
//! (`intent-set-linked-status-v1.json`).

use corral_adapters::linked::{
    DotLook, LinkedApp, LinkedSettings, LinkedStatus, LinkedStatuses, STATUS_LASTS_MS,
};
use corral_desktop_lib::bridge::{Intent, decode_intent};
use corral_desktop_lib::corral_order::CorralOrder;
use corral_desktop_lib::corral_state::CorralState;
use corral_desktop_lib::linked::{LinkedStatusStore, LinkedStoreError, MAX_LINKED_BYTES};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

const NOW: u64 = 1_794_744_000_000;
const ROSTER: &str =
    include_str!("../../../../native/CorralNative/Fixtures/bridge/roster-linked-status-v1.json");
const SET: &str = include_str!(
    "../../../../native/CorralNative/Fixtures/bridge/intent-set-linked-status-v1.json"
);

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corral-linked-status-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir); // A leftover from an earlier run, if any.
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn both() -> LinkedSettings {
    LinkedSettings {
        muse: true,
        dot: Some(DotLook::Felipe),
    }
}

fn state(linked: LinkedSettings) -> CorralState {
    CorralState::open(
        CorralOrder::open(None),
        vec![LinkedApp::Muse.agent_card(), LinkedApp::Dot.agent_card()],
        linked,
        NOW,
    )
}

fn roster(state: &CorralState, now: u64) -> Value {
    serde_json::from_slice(&state.snapshot(now).to_bytes().expect("bytes")).expect("json")
}

fn statuses(muse: Option<LinkedStatus>, dot: Option<LinkedStatus>) -> LinkedStatuses {
    let mut s = LinkedStatuses::default();
    s.set(LinkedApp::Muse, muse, NOW);
    s.set(LinkedApp::Dot, dot, NOW);
    s
}

// ---- TP-LINK-07: kept in Corral's folder ---------------------------------------------------------

#[test]
fn tp_link_07_nothing_saved_means_no_status() {
    let store = LinkedStatusStore::new(scratch().join("linked-status.json"));
    assert_eq!(store.load(), Ok(LinkedStatuses::default()));
}

#[test]
fn tp_link_07_statuses_are_saved_whole_and_read_back() {
    let dir = scratch();
    let store = LinkedStatusStore::new(dir.join("linked-status.json"));
    let set = statuses(Some(LinkedStatus::Working), Some(LinkedStatus::Done));
    store.save(&set).expect("save");
    assert_eq!(store.load(), Ok(set));
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["linked-status.json"], "no temp file left behind");
}

#[test]
fn tp_link_07_a_damaged_or_huge_file_is_an_error_not_a_guess() {
    let dir = scratch();
    let path = dir.join("linked-status.json");
    let store = LinkedStatusStore::new(&path);
    std::fs::write(&path, b"{\"muse\": {\"status\": \"asleep\"").expect("write");
    assert!(matches!(store.load(), Err(LinkedStoreError::Malformed(_))));
    std::fs::write(&path, vec![b' '; MAX_LINKED_BYTES + 1]).expect("write");
    assert_eq!(
        store.load(),
        Err(LinkedStoreError::TooLarge(MAX_LINKED_BYTES + 1))
    );
}

// ---- TP-LINK-08: sent with the linked apps, set from the menu ------------------------------------

#[test]
fn tp_link_08_the_roster_carries_each_shown_app_s_status_as_the_fixture_swift_decodes() {
    let mut st = state(both());
    assert!(st.set_linked_statuses(
        statuses(
            Some(LinkedStatus::Working),
            Some(LinkedStatus::WaitingOnYou)
        ),
        NOW
    ));
    let want: Value = serde_json::from_str(ROSTER).expect("fixture");
    assert_eq!(roster(&st, NOW), want);
    assert!(
        !st.set_linked_statuses(
            statuses(
                Some(LinkedStatus::Working),
                Some(LinkedStatus::WaitingOnYou)
            ),
            NOW
        ),
        "the same statuses are no change"
    );
}

#[test]
fn tp_link_08_without_a_status_the_roster_is_as_before() {
    let mut st = state(both());
    let before = roster(&st, NOW);
    assert!(!st.set_linked_statuses(LinkedStatuses::default(), NOW));
    assert_eq!(roster(&st, NOW), before);
    assert_eq!(
        before["links"],
        serde_json::json!({"muse": true, "dot": "felipe"})
    );
}

#[test]
fn tp_link_08_a_hidden_app_s_status_isn_t_sent() {
    let mut st = state(LinkedSettings {
        muse: true,
        dot: None,
    });
    st.set_linked_statuses(statuses(None, Some(LinkedStatus::Working)), NOW);
    assert_eq!(roster(&st, NOW)["links"], serde_json::json!({"muse": true}));
}

#[test]
fn tp_link_08_a_lapsed_status_leaves_the_roster_and_is_noticed_once() {
    let mut st = state(both());
    st.set_linked_statuses(statuses(Some(LinkedStatus::Working), None), NOW);
    assert!(!st.linked_statuses_lapsed(NOW + STATUS_LASTS_MS - 1));
    assert_eq!(
        roster(&st, NOW + STATUS_LASTS_MS - 1)["links"]["museStatus"],
        "working"
    );
    assert!(
        st.linked_statuses_lapsed(NOW + STATUS_LASTS_MS),
        "time to send the roster"
    );
    assert!(
        roster(&st, NOW + STATUS_LASTS_MS)["links"]
            .get("museStatus")
            .is_none()
    );
    assert!(!st.linked_statuses_lapsed(NOW + STATUS_LASTS_MS + 1));
}

#[test]
fn tp_link_08_the_menu_sets_and_clears_a_status() {
    assert_eq!(
        decode_intent(SET.as_bytes()).expect("setLinkedStatus"),
        Intent::SetLinkedStatus {
            app: LinkedApp::Muse,
            status: Some(LinkedStatus::WaitingOnYou),
        }
    );
    assert_eq!(
        decode_intent(br#"{"v":1,"intent":{"kind":"setLinkedStatus","id":"dot"}}"#).expect("clear"),
        Intent::SetLinkedStatus {
            app: LinkedApp::Dot,
            status: None,
        }
    );
    for refused in [
        br#"{"v":1,"intent":{"kind":"setLinkedStatus","id":"muse","status":"asleep"}}"#.as_slice(),
        br#"{"v":1,"intent":{"kind":"setLinkedStatus","id":"grok","status":"done"}}"#,
        br#"{"v":1,"intent":{"kind":"setLinkedStatus","id":"muse","status":"done","until":1}}"#,
    ] {
        assert!(
            decode_intent(refused).is_err(),
            "{}",
            String::from_utf8_lossy(refused)
        );
    }
}
