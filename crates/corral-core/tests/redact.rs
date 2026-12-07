//! TP-SEC-04: anything shaped like a key or token is redacted before Corral writes it down
//! (security model T6; security review 2026-12-03, open item 2). Keys come only from the Keychain
//! at call time, so none should reach a log or trace; this is the net under that rule, in case a
//! provider's error, an agent's output or a tool's result repeats one.

use corral_core::redact::{REDACTED, redact};

// Made-up keys in each provider's shape; none is real.
const XAI: &str = "xai-CanaryQ7v2LmN9pRt4sWx8yZa3bCd5eFg6"; // gitleaks:allow
const OPENAI: &str = "sk-proj-CanaryQ7v2LmN9pRt4sWx8yZa3bCd5"; // gitleaks:allow
const OPENAI_OLD: &str = "sk-CanaryQ7v2LmN9pRt4sWx8yZa3bCd5eFg6h"; // gitleaks:allow
const ANTHROPIC: &str = "sk-ant-api03-CanaryQ7v2LmN9pRt4sWx8yZa3-Wq9z"; // gitleaks:allow
const META: &str = "mma-CanaryQ7v2LmN9pRt4sWx8yZa3bCd5eFg6"; // gitleaks:allow
const GOOGLE: &str = "AIzaSyCanaryQ7v2LmN9pRt4sWx8yZa3bCd5eF"; // gitleaks:allow
const GITHUB: &str = "ghp_CanaryQ7v2LmN9pRt4sWx8yZa3bCd5eFg6hJ"; // gitleaks:allow
const JWT: &str = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJjYW5hcnkifQ.Q7v2LmN9pRt4sWx8yZa3bCd5"; // gitleaks:allow

#[test]
fn tp_sec_04_every_provider_s_key_shape_is_redacted() {
    for key in [
        XAI, OPENAI, OPENAI_OLD, ANTHROPIC, META, GOOGLE, GITHUB, JWT,
    ] {
        let said = format!("The request failed: invalid key {key}. Try again.");
        let clean = redact(&said);
        assert!(!clean.contains(key), "{key} survived: {clean}");
        assert_eq!(
            clean,
            format!("The request failed: invalid key {REDACTED}. Try again.")
        );
    }
}

#[test]
fn tp_sec_04_a_bearer_token_keeps_its_scheme_and_loses_its_value() {
    let token = "Q7v2LmN9pRt4sWx8yZa3bCd5eFg6hJk1"; // gitleaks:allow
    for header in [
        format!("Authorization: Bearer {token}"),
        format!("authorization: bearer {token}"),
    ] {
        let clean = redact(&header);
        assert!(!clean.contains(token), "{clean}");
        assert!(clean.ends_with(&format!(" {REDACTED}")), "{clean}");
    }
}

#[test]
fn tp_sec_04_keys_inside_json_stay_valid_json() {
    let json =
        format!(r#"{{"error":{{"message":"Incorrect API key provided: {OPENAI}","code":401}}}}"#);
    let clean = redact(&json);
    let value: serde_json::Value = serde_json::from_str(&clean).expect("still JSON");
    assert_eq!(
        value["error"]["message"],
        format!("Incorrect API key provided: {REDACTED}")
    );
    assert_eq!(value["error"]["code"], 401);
}

#[test]
fn tp_sec_04_ordinary_text_is_left_alone() {
    for text in [
        "A risk-free plan for the task-assistant: sk-8 and xai-1 are model names.",
        "The key ending in …7Qm2 is set.",
        "Bearer of bad news",
        "eyJ is how base64 JSON starts.",
        "https://console.x.ai/team/keys",
        "",
    ] {
        assert_eq!(redact(text), text, "changed {text:?}");
    }
    // Nothing to redact borrows the text as it was.
    assert!(matches!(redact("plain"), std::borrow::Cow::Borrowed(_)));
}

#[test]
fn tp_sec_04_redacting_twice_changes_nothing_more() {
    let once = redact(&format!("{XAI} and {ANTHROPIC}")).into_owned();
    assert_eq!(once, format!("{REDACTED} and {REDACTED}"));
    assert_eq!(redact(&once), once);
}
