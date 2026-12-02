//! TP-LINK-06: a linked app's status, set by you (decided 2026-12-02). Corral can't see what
//! consumer Muse or your dot is doing, so you set it yourself: Working, Waiting on you or Done.
//! Corral can't tell when it stops being true either, so a status clears itself a day after you
//! set it.

use corral_adapters::linked::{
    DotLook, LinkedApp, LinkedSettings, LinkedStatus, LinkedStatuses, STATUS_LASTS_MS,
};
use serde_json::json;

const NOW: u64 = 1_794_744_000_000;

#[test]
fn tp_link_06_the_statuses_and_their_words() {
    let ids: Vec<&str> = LinkedStatus::ALL.iter().map(|s| s.id()).collect();
    assert_eq!(ids, ["working", "waitingOnYou", "done"]);
    let titles: Vec<&str> = LinkedStatus::ALL.iter().map(|s| s.title()).collect();
    assert_eq!(titles, ["Working", "Waiting on you", "Done"]);
    for status in LinkedStatus::ALL {
        assert_eq!(LinkedStatus::from_id(status.id()), Some(status));
    }
    assert_eq!(LinkedStatus::from_id("Working"), None, "exact");
    assert_eq!(LinkedStatus::from_id("asleep"), None);
}

#[test]
fn tp_link_06_a_status_holds_for_a_day_then_clears() {
    assert_eq!(STATUS_LASTS_MS, 24 * 60 * 60 * 1000);
    let mut s = LinkedStatuses::default();
    assert_eq!(
        s.current(LinkedApp::Muse, NOW),
        None,
        "no status by default"
    );
    assert!(s.set(LinkedApp::Muse, Some(LinkedStatus::Working), NOW));
    assert_eq!(s.current(LinkedApp::Muse, NOW), Some(LinkedStatus::Working));
    assert_eq!(
        s.current(LinkedApp::Muse, NOW + STATUS_LASTS_MS - 1),
        Some(LinkedStatus::Working)
    );
    assert_eq!(s.current(LinkedApp::Muse, NOW + STATUS_LASTS_MS), None);
    assert_eq!(s.current(LinkedApp::Dot, NOW), None, "each app has its own");
}

#[test]
fn tp_link_06_setting_it_again_restarts_the_day_and_clearing_removes_it() {
    let mut s = LinkedStatuses::default();
    assert!(s.set(LinkedApp::Dot, Some(LinkedStatus::Working), NOW));
    assert!(
        !s.set(LinkedApp::Dot, Some(LinkedStatus::Working), NOW),
        "the same status at the same time is no change"
    );
    assert!(s.set(LinkedApp::Dot, Some(LinkedStatus::Working), NOW + 1_000));
    assert_eq!(
        s.current(LinkedApp::Dot, NOW + STATUS_LASTS_MS + 500),
        Some(LinkedStatus::Working),
        "its day starts again"
    );
    assert!(s.set(LinkedApp::Dot, Some(LinkedStatus::Done), NOW + 2_000));
    assert_eq!(
        s.current(LinkedApp::Dot, NOW + 2_000),
        Some(LinkedStatus::Done)
    );
    assert!(s.set(LinkedApp::Dot, None, NOW + 3_000));
    assert_eq!(s.current(LinkedApp::Dot, NOW + 3_000), None);
    assert!(
        !s.set(LinkedApp::Dot, None, NOW + 4_000),
        "nothing to clear"
    );
}

#[test]
fn tp_link_06_a_status_set_later_than_now_isn_t_shown() {
    // The Mac's clock went back: Corral can't tell how old it is, so it doesn't show it.
    let mut s = LinkedStatuses::default();
    s.set(LinkedApp::Muse, Some(LinkedStatus::Working), NOW + 60_000);
    assert_eq!(s.current(LinkedApp::Muse, NOW), None);
}

#[test]
fn tp_link_06_lapsed_statuses_are_forgotten_once() {
    let mut s = LinkedStatuses::default();
    s.set(LinkedApp::Muse, Some(LinkedStatus::Working), NOW);
    s.set(LinkedApp::Dot, Some(LinkedStatus::Done), NOW + 3_600_000);
    assert!(!s.forget_lapsed(NOW + STATUS_LASTS_MS - 1));
    assert!(s.forget_lapsed(NOW + STATUS_LASTS_MS));
    assert_eq!(s.muse, None);
    assert!(s.dot.is_some());
    assert!(!s.forget_lapsed(NOW + STATUS_LASTS_MS + 1));
}

#[test]
fn tp_link_06_hiding_an_app_forgets_its_status() {
    let mut s = LinkedStatuses::default();
    s.set(LinkedApp::Muse, Some(LinkedStatus::Working), NOW);
    s.set(LinkedApp::Dot, Some(LinkedStatus::Done), NOW);
    let dot_only = LinkedSettings {
        muse: false,
        dot: Some(DotLook::Ring),
    };
    assert!(s.keep_shown(&dot_only));
    assert_eq!(s.current(LinkedApp::Muse, NOW), None);
    assert_eq!(s.current(LinkedApp::Dot, NOW), Some(LinkedStatus::Done));
    assert!(!s.keep_shown(&dot_only));
}

#[test]
fn tp_link_06_saved_as_plain_json() {
    let mut s = LinkedStatuses::default();
    assert_eq!(serde_json::to_value(s).expect("json"), json!({}));
    s.set(LinkedApp::Muse, Some(LinkedStatus::WaitingOnYou), NOW);
    let saved = serde_json::to_value(s).expect("json");
    assert_eq!(
        saved,
        json!({"muse": {"status": "waitingOnYou", "setAtMs": NOW}})
    );
    let back: LinkedStatuses = serde_json::from_value(saved).expect("read back");
    assert_eq!(back, s);
    assert!(
        serde_json::from_value::<LinkedStatuses>(
            json!({"muse": {"status": "asleep", "setAtMs": NOW}})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<LinkedStatuses>(
            json!({"grok": {"status": "done", "setAtMs": NOW}})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<LinkedStatuses>(
            json!({"muse": {"status": "done", "setAtMs": NOW, "note": "x"}})
        )
        .is_err()
    );
}
