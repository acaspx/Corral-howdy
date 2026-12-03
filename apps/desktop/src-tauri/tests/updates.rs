//! TP-UPD-08..10: updates in the app (M8 item 2; decided 2026-12-03). Corral checks on launch and
//! once a day, the main window offers "Update to 0.2.0", and the update installs only when the
//! user agrees and no agent is working; then Corral restarts. Beta updates are a setting, kept in
//! `updates.json`. A build without the update key built in never checks.

use corral_desktop_lib::updates::{Found, Updates};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const DAY: u64 = 24 * 60 * 60 * 1000;

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corral-updates-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir); // A leftover from an earlier run, if any.
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn found(version: &str) -> Found {
    Found {
        version: version.into(),
        notes: "What changed.".into(),
    }
}

fn updates() -> (Updates, PathBuf) {
    let path = scratch().join("updates.json");
    (Updates::open(&path, "0.1.0", true), path)
}

#[test]
fn tp_upd_08_before_any_check_there_s_nothing_to_install() {
    let (u, _) = updates();
    let v = u.view();
    assert_eq!(v.current, "0.1.0");
    assert!(v.enabled);
    assert!(!v.beta);
    assert_eq!(v.available, None);
    assert_eq!(v.checked_at_ms, None);
    assert_eq!(v.error, None);
    assert!(u.due(1_000));
    assert_eq!(
        u.may_install(),
        Err("There's no update to install.".to_owned())
    );
}

#[test]
fn tp_upd_08_a_check_finds_an_update_and_a_later_one_finds_none() {
    let (u, _) = updates();
    u.checked(1_000, Ok(Some(found("0.2.0"))));
    let v = u.view();
    assert_eq!(
        v.available.as_ref().map(|a| a.version.as_str()),
        Some("0.2.0")
    );
    assert_eq!(
        v.available.as_ref().map(|a| a.notes.as_str()),
        Some("What changed.")
    );
    assert_eq!(v.checked_at_ms, Some(1_000));
    assert!(!u.due(1_000 + DAY - 1));
    assert!(u.due(1_000 + DAY));
    u.checked(2_000, Ok(None));
    assert_eq!(u.view().available, None);
}

#[test]
fn tp_upd_08_a_failed_check_says_why_and_keeps_what_it_knew() {
    let (u, _) = updates();
    u.checked(1_000, Ok(Some(found("0.2.0"))));
    u.checked(
        2_000,
        Err("GitHub and studioacas.com couldn't be reached".into()),
    );
    let v = u.view();
    assert_eq!(
        v.error.as_deref(),
        Some("GitHub and studioacas.com couldn't be reached")
    );
    assert_eq!(
        v.available.as_ref().map(|a| a.version.as_str()),
        Some("0.2.0")
    );
    assert_eq!(v.checked_at_ms, Some(1_000), "the last check that worked");
    assert!(u.due(2_000 + 1), "it tries again on the next hourly look");
    u.checked(3_000, Ok(None));
    assert_eq!(u.view().error, None);
}

#[test]
fn tp_upd_09_it_installs_only_when_no_agent_is_working() {
    let (u, _) = updates();
    let working = Arc::new(AtomicUsize::new(2));
    let count = Arc::clone(&working);
    u.attach(Arc::new(move || count.load(Ordering::SeqCst)));
    u.checked(1_000, Ok(Some(found("0.2.0"))));
    assert_eq!(
        u.may_install(),
        Err("Corral restarts to update once no agent is working. 2 are working now.".to_owned())
    );
    let v = u.view();
    assert_eq!(v.working, 2);
    assert!(!v.can_install);
    working.store(1, Ordering::SeqCst);
    assert_eq!(
        u.may_install(),
        Err("Corral restarts to update once no agent is working. 1 is working now.".to_owned())
    );
    working.store(0, Ordering::SeqCst);
    assert_eq!(u.may_install(), Ok(()));
    assert!(u.view().can_install);
}

#[test]
fn tp_upd_10_beta_updates_are_a_saved_setting() {
    let (u, path) = updates();
    assert!(u.set_beta(true).expect("saved"));
    assert_eq!(
        std::fs::read_to_string(&path).expect("file"),
        r#"{"beta":true}"#
    );
    assert!(u.view().beta);
    let again = Updates::open(&path, "0.1.0", true);
    assert!(again.view().beta, "kept across launches");
    assert!(!again.set_beta(false).expect("saved"));
    assert!(!Updates::open(&path, "0.1.0", true).view().beta);
}

#[test]
fn tp_upd_10_a_damaged_setting_means_stable_and_says_so() {
    let (_, path) = updates();
    std::fs::write(&path, b"{\"beta\": \"yes\"}").expect("damage");
    let u = Updates::open(&path, "0.1.0", true);
    let v = u.view();
    assert!(!v.beta);
    assert!(
        v.error
            .as_deref()
            .is_some_and(|e| e.contains("update settings")),
        "{:?}",
        v.error
    );
}

#[test]
fn tp_upd_10_a_build_without_the_update_key_never_checks_or_installs() {
    let path = scratch().join("updates.json");
    let u = Updates::open(&path, "0.1.0", false);
    assert!(!u.view().enabled);
    assert!(!u.due(1_000));
    u.checked(1_000, Ok(Some(found("0.2.0"))));
    assert_eq!(
        u.may_install(),
        Err("This build of Corral doesn't update itself.".to_owned())
    );
}
