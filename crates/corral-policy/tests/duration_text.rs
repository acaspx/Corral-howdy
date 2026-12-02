//! A timeout's text is checked, never trusted to be ASCII (FZ-01's first finding, 2026-12-01):
//! `checkpoint_timeout = "1̒"` ends in a two-byte character, and splitting off its last byte as
//! the unit panicked in the middle of that character. A profile or an edit with such a timeout is
//! refused like any other bad one, wherever it comes from: a saved profile, a manifest, or the
//! policy editor's field.

use corral_policy::{PolicyError, Profile};

#[test]
fn tp_ped_03_a_timeout_ending_in_a_multibyte_character_is_refused_not_a_panic() {
    for text in [
        "1\u{312}",
        "\u{312}",
        "5\u{e9}",
        "30\u{1F600}",
        "\u{1F600}m",
        "m",
    ] {
        let profile = format!("checkpoint_timeout = \"{text}\"\n");
        match Profile::from_toml(&profile) {
            Err(PolicyError::BadDuration(said)) => assert_eq!(said, text),
            other => panic!("{text:?}: expected BadDuration, got {other:?}"),
        }
    }
}

#[test]
fn tp_ped_03_good_timeouts_still_read() {
    for (text, seconds) in [("90s", 90), ("30m", 1_800), ("2h", 7_200)] {
        let profile = Profile::from_toml(&format!("checkpoint_timeout = {text:?}\n"))
            .unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(profile.checkpoint_timeout.as_secs(), seconds, "{text}");
    }
}

#[test]
fn tp_ped_03_the_editor_s_timeout_field_refuses_one_too() {
    use corral_policy::{Policy, ProfileEdit};
    let policy = Policy::new(Profile::default());
    for text in ["1\u{312}", "5\u{e9}", "\u{1F600}"] {
        let mut edit = ProfileEdit::from(policy.profile());
        edit.checkpoint_timeout = text.into();
        assert_eq!(
            policy.edited(&edit).map(|_| ()),
            Err(PolicyError::BadDuration(text.into())),
            "{text:?}"
        );
    }
}
