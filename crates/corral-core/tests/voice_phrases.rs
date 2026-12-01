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

// ---- What Apple's engine heard (TP-VOICE-08) ----------------------------------------------
// `heard-2026-11-30.tsv` is the voice eval's transcript of the phrase set from a real Mac:
// capitals, full stops, "Pause, Claude." with a comma, "grock", "claw code". Each line is taken
// as the command its phrase is (a task to the same agents, its words as heard), except an
// approve with a misheard name, which needs the name itself and so stays dictation.

const HEARD: &str =
    include_str!("../../../native/CorralNative/Fixtures/voice/heard-2026-11-30.tsv");

#[test]
fn tp_voice_08_what_the_engine_heard_is_taken_as_the_command_said() {
    let agents = agents();
    let mut lines = 0;
    for line in HEARD.lines().filter(|l| !l.trim().is_empty()) {
        let (phrase, heard) = line.split_once('\t').expect("phrase<TAB>heard");
        lines += 1;
        let meant = hear(phrase, &agents);
        let took = hear(heard, &agents);
        let words = |text: &str| -> String {
            text.to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || c.is_whitespace())
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let misheard_approve = phrase.starts_with("approve ") && words(heard) != words(phrase);
        if misheard_approve {
            assert!(
                matches!(took, Spoken::Dictation(_)),
                "{heard:?}: approve needs the name itself"
            );
        } else if let (
            Spoken::Task { agents: to, .. },
            Spoken::Task {
                agents: meant_to, ..
            },
        ) = (&took, &meant)
        {
            // A task's words are kept as heard, misheard ones too; who it goes to must match.
            assert_eq!(to, meant_to, "{heard:?} for {phrase:?}");
        } else {
            assert_eq!(took, meant, "{heard:?} for {phrase:?}");
        }
    }
    assert_eq!(lines, phrases().len());
}

#[test]
fn tp_voice_08_punctuation_after_the_verb_changes_nothing() {
    let agents = agents();
    assert_eq!(
        hear("Pause, Claude.", &agents),
        Spoken::Pause(vec![AgentId::from("claude")])
    );
    assert_eq!(
        hear("Pause, claw code.", &agents),
        Spoken::Pause(vec![AgentId::from("claude-code")])
    );
    assert_eq!(
        hear("Approve, Claude.", &agents),
        Spoken::Approve(AgentId::from("claude"))
    );
    assert_eq!(
        hear("Stop: everyone!", &agents),
        Spoken::Stop(agents.iter().map(|a| a.id.clone()).collect())
    );
}
