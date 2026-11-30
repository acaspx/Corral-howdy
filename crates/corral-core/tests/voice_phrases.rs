//! The command phrase set for M6's exit check (WER ≤ 5%; ADR-018): every phrase in
//! `native/CorralNative/Fixtures/voice/command-phrases.txt` is a command the core hears as one,
//! so the nightly voice eval scores words Corral acts on. With the agents Grok, Claude, GPT and
//! Claude Code, as in the fixture's README.

use corral_core::ids::AgentId;
use corral_core::mention::Addressee;
use corral_core::voice::{Spoken, hear};

const PHRASES: &str =
    include_str!("../../../native/CorralNative/Fixtures/voice/command-phrases.txt");

fn agents() -> Vec<Addressee> {
    [
        ("grok", "Grok"),
        ("claude", "Claude"),
        ("gpt", "GPT"),
        ("claude-code", "Claude Code"),
    ]
    .into_iter()
    .map(|(id, name)| Addressee {
        id: AgentId::from(id),
        name: name.into(),
        shown: true,
    })
    .collect()
}

fn phrases() -> Vec<&'static str> {
    PHRASES.lines().collect()
}

#[test]
fn the_phrase_set_is_one_command_per_line() {
    let phrases = phrases();
    assert!(
        phrases.len() >= 30,
        "enough phrases to measure 5%: {}",
        phrases.len()
    );
    for phrase in &phrases {
        assert_eq!(phrase.trim(), *phrase, "no padding: {phrase:?}");
        assert!(!phrase.is_empty(), "no blank lines");
    }
    let mut seen = phrases.clone();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), phrases.len(), "no phrase twice");
}

#[test]
fn every_phrase_is_a_command_the_core_hears() {
    let agents = agents();
    for phrase in phrases() {
        if let Spoken::Dictation(_) = hear(phrase, &agents) {
            panic!("{phrase:?} is dictation, not a command");
        }
    }
}

#[test]
fn every_verb_and_every_agent_is_in_the_set() {
    let phrases = phrases();
    for verb in ["stop", "pause", "approve", "deny", "ask", "tell", "deploy"] {
        assert!(
            phrases.iter().any(|p| p.starts_with(&format!("{verb} "))),
            "{verb}"
        );
    }
    for name in ["Grok", "Claude", "GPT", "Claude Code", "everyone"] {
        assert!(phrases.iter().any(|p| p.contains(name)), "{name}");
    }
}

#[test]
fn claude_code_is_heard_as_claude_code_not_claude() {
    assert_eq!(
        hear("stop Claude Code", &agents()),
        Spoken::Stop(vec![AgentId::from("claude-code")])
    );
}
