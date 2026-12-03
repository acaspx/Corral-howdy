//! TP-UPD-01..06: updates (M8 item 2; decided 2026-12-03). Corral checks on launch and once a
//! day, asks before installing, and never restarts while an agent is working. It reads GitHub
//! Releases first, then studioacas.com/corral/updates. Stable releases go to everyone; a beta
//! (`0.2.0-beta.1`) only to those who turned on beta updates, whose feed also carries any newer
//! stable release. What's decided here is pure: the feeds a published release makes, where the
//! app looks, and when it may check or restart.

use corral_update::{
    CHECK_EVERY_MS, Channel, Feeds, GITHUB_FEED, Manifest, PLATFORM, UpdateError, UpdateSettings,
    WEBSITE_FEED, due, may_restart, parse_version, publish,
};
use serde_json::json;

fn release(version: &str) -> Manifest {
    Manifest::new(
        version,
        "What changed.",
        "2026-12-03T18:00:00Z",
        "c2lnbmF0dXJl",
        &format!("{GITHUB_FEED}/../v{version}/Corral-{version}-macos-arm64.app.tar.gz"),
    )
}

#[test]
fn tp_upd_01_versions_and_their_channels() {
    assert_eq!(
        Channel::of(&parse_version("v0.2.0").expect("v")),
        Channel::Stable
    );
    assert_eq!(
        Channel::of(&parse_version("0.2.0-beta.1").expect("v")),
        Channel::Beta
    );
    assert!(parse_version("0.2").is_err());
    assert!(parse_version("latest").is_err());
    assert!(parse_version("0.2.0-beta.1").expect("v") < parse_version("0.2.0").expect("v"));
    assert_eq!(Channel::Stable.id(), "stable");
    assert_eq!(Channel::Beta.id(), "beta");
}

#[test]
fn tp_upd_02_the_app_reads_github_first_then_the_website() {
    assert_eq!(
        GITHUB_FEED,
        "https://github.com/acaspx/Corral-howdy/releases/download/updates"
    );
    assert_eq!(WEBSITE_FEED, "https://studioacas.com/corral/updates");
    assert_eq!(
        Channel::Stable.endpoints(),
        [
            "https://github.com/acaspx/Corral-howdy/releases/download/updates/stable.json",
            "https://studioacas.com/corral/updates/stable.json",
        ]
    );
    assert_eq!(
        Channel::Beta.endpoints(),
        [
            "https://github.com/acaspx/Corral-howdy/releases/download/updates/beta.json",
            "https://studioacas.com/corral/updates/beta.json",
        ]
    );
    assert_eq!(UpdateSettings::default().channel(), Channel::Stable);
    assert_eq!(UpdateSettings { beta: true }.channel(), Channel::Beta);
}

#[test]
fn tp_upd_03_a_manifest_is_tauri_s_format_for_this_mac() {
    let m = release("0.2.0");
    assert_eq!(PLATFORM, "darwin-aarch64");
    assert_eq!(
        serde_json::to_value(&m).expect("json"),
        json!({
            "version": "0.2.0",
            "notes": "What changed.",
            "pub_date": "2026-12-03T18:00:00Z",
            "platforms": {"darwin-aarch64": {
                "signature": "c2lnbmF0dXJl",
                "url": format!("{GITHUB_FEED}/../v0.2.0/Corral-0.2.0-macos-arm64.app.tar.gz"),
            }},
        })
    );
    let back: Manifest =
        serde_json::from_value(serde_json::to_value(&m).expect("json")).expect("read");
    assert_eq!(back, m);
    let site = m.on_website().expect("site");
    assert_eq!(
        site.platforms[PLATFORM].url,
        "https://studioacas.com/corral/updates/Corral-0.2.0-macos-arm64.app.tar.gz"
    );
}

#[test]
fn tp_upd_04_a_stable_release_goes_to_both_feeds() {
    let feeds = publish(release("0.2.0"), Feeds::default()).expect("first");
    assert_eq!(
        feeds.stable.as_ref().map(|m| m.version.as_str()),
        Some("0.2.0")
    );
    assert_eq!(
        feeds.beta.as_ref().map(|m| m.version.as_str()),
        Some("0.2.0")
    );
}

#[test]
fn tp_upd_04_a_beta_goes_only_to_the_beta_feed() {
    let feeds = publish(release("0.2.0"), Feeds::default()).expect("stable");
    let feeds = publish(release("0.3.0-beta.1"), feeds).expect("beta");
    assert_eq!(
        feeds.stable.as_ref().map(|m| m.version.as_str()),
        Some("0.2.0")
    );
    assert_eq!(
        feeds.beta.as_ref().map(|m| m.version.as_str()),
        Some("0.3.0-beta.1")
    );
}

#[test]
fn tp_upd_04_a_stable_fix_doesn_t_take_beta_users_back() {
    let feeds = publish(release("0.3.0-beta.1"), Feeds::default()).expect("beta");
    let feeds = publish(release("0.2.1"), feeds).expect("fix");
    assert_eq!(
        feeds.stable.as_ref().map(|m| m.version.as_str()),
        Some("0.2.1")
    );
    assert_eq!(
        feeds.beta.as_ref().map(|m| m.version.as_str()),
        Some("0.3.0-beta.1"),
        "the beta is newer"
    );
    let feeds = publish(release("0.3.0"), feeds).expect("the release");
    assert_eq!(
        feeds.beta.as_ref().map(|m| m.version.as_str()),
        Some("0.3.0")
    );
}

#[test]
fn tp_upd_04_an_older_release_on_its_own_channel_is_refused_and_the_same_one_replaces() {
    let feeds = publish(release("0.2.0"), Feeds::default()).expect("stable");
    assert_eq!(
        publish(release("0.1.9"), feeds.clone()),
        Err(UpdateError::Older {
            published: "0.1.9".into(),
            current: "0.2.0".into(),
        })
    );
    let mut again = release("0.2.0");
    again.notes = "Better notes.".into();
    let feeds = publish(again, feeds).expect("the same version again");
    assert_eq!(feeds.stable.expect("stable").notes, "Better notes.");
}

#[test]
fn tp_upd_04_a_feed_with_a_bad_version_is_an_error() {
    let mut bad = release("0.2.0");
    bad.version = "soon".into();
    assert!(matches!(
        publish(bad, Feeds::default()),
        Err(UpdateError::Version(_))
    ));
}

#[test]
fn tp_upd_05_checks_on_launch_and_once_a_day() {
    assert_eq!(CHECK_EVERY_MS, 24 * 60 * 60 * 1000);
    assert!(due(None, 1_000), "never checked: check");
    assert!(!due(Some(1_000), 1_000 + CHECK_EVERY_MS - 1));
    assert!(due(Some(1_000), 1_000 + CHECK_EVERY_MS));
    assert!(due(Some(5_000), 1_000), "the clock went back: check");
}

#[test]
fn tp_upd_06_never_restarts_while_an_agent_is_working() {
    assert!(may_restart(0));
    assert!(!may_restart(1));
}

#[test]
fn tp_upd_06_the_beta_setting_is_plain_json() {
    assert_eq!(
        serde_json::to_value(UpdateSettings { beta: true }).expect("json"),
        json!({"beta": true})
    );
    assert!(serde_json::from_value::<UpdateSettings>(json!({"beta": true, "x": 1})).is_err());
    assert_eq!(
        serde_json::from_value::<UpdateSettings>(json!({})).expect("empty"),
        UpdateSettings::default()
    );
}
