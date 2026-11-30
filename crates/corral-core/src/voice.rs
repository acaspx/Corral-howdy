//! What a spoken phrase does (M6; TP-VOICE-02, TP-VOICE-04; ADR-018). Apple's on-device speech
//! engine turns push-to-talk into text in the Swift layer; only that text reaches the core, and
//! only the core decides what it does.
//!
//! A command is a verb at the very start, then agents the corral knows, by name in any case (with
//! or without its spaces) or ID, the way the prompt bar's `@` names them:
//!
//! - `stop` and `pause` one or more agents (`Scout, Grok and Claude Code`), or `everyone`.
//! - `ask`, `tell` or `deploy` one or more agents `to` a task.
//! - `approve` and `deny` one agent's open checkpoint. A spoken approve reaches the policy as the
//!   voice gesture, which can't approve a high or critical action (TP-POL-09);
//!   [`voice_cant_approve`] says what to do instead.
//!
//! Anything else is dictation: the words go to the prompt bar, unsent (TP-VOICE-01). So is a
//! command with a name the corral doesn't know, so a misheard name never acts.

use crate::domain::Risk;
use crate::ids::AgentId;
use crate::mention::{Addressee, named};

/// What a spoken phrase does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spoken {
    /// Not a command: the words, trimmed, for the prompt bar, unsent.
    Dictation(String),
    /// Give these agents this task.
    Task {
        /// The agents named, each once, in the order said.
        agents: Vec<AgentId>,
        /// The task, as said.
        task: String,
    },
    /// Pause these agents.
    Pause(Vec<AgentId>),
    /// Stop these agents.
    Stop(Vec<AgentId>),
    /// Approve this agent's open checkpoint, with the voice gesture.
    Approve(AgentId),
    /// Deny this agent's open checkpoint.
    Deny(AgentId),
}

/// The words that name every agent.
const EVERYONE: [&str; 3] = ["everyone", "everybody", "all"];

/// What `transcript` does, given the corral's `agents`.
pub fn hear(transcript: &str, agents: &[Addressee]) -> Spoken {
    let said = transcript.trim();
    command(said, agents).unwrap_or_else(|| Spoken::Dictation(said.to_owned()))
}

/// Why a spoken approve of a `risk` checkpoint was refused, and what to do instead; `None` when
/// voice may approve it. The policy decides (TP-POL-09); this only says it.
pub fn voice_cant_approve(risk: Risk) -> Option<&'static str> {
    match risk {
        Risk::Normal => None,
        Risk::High => Some("Voice can't approve a high-risk action. Click Approve on its card."),
        Risk::Critical => {
            Some("Voice can't approve a critical action. Approve it with Touch ID on its card.")
        }
    }
}

fn command(said: &str, agents: &[Addressee]) -> Option<Spoken> {
    let (verb, rest) = said.split_once(char::is_whitespace)?;
    let verb = verb.to_lowercase();
    let rest = rest.trim();
    // Names end at the end, so trailing punctuation goes; a task keeps its own.
    let named_only = rest.trim_end_matches(['.', '!', '?']).trim_end();
    match verb.as_str() {
        "stop" => targets(named_only, agents).map(Spoken::Stop),
        "pause" => targets(named_only, agents).map(Spoken::Pause),
        "approve" | "deny" => {
            let [agent] = <[AgentId; 1]>::try_from(names(named_only, agents)?).ok()?;
            Some(if verb == "approve" {
                Spoken::Approve(agent)
            } else {
                Spoken::Deny(agent)
            })
        }
        "ask" | "tell" | "deploy" => task(rest, agents),
        _ => None,
    }
}

/// The agents `text` names, all of it, or every agent for "everyone".
fn targets(text: &str, agents: &[Addressee]) -> Option<Vec<AgentId>> {
    if EVERYONE.iter().any(|word| text.eq_ignore_ascii_case(word)) {
        return (!agents.is_empty()).then(|| agents.iter().map(|a| a.id.clone()).collect());
    }
    names(text, agents)
}

/// The agents `text` names, all of it: names joined by commas, `and` or `&`. `None` if any part
/// isn't an agent's name.
fn names(text: &str, agents: &[Addressee]) -> Option<Vec<AgentId>> {
    let (chosen, rest) = leading_names(text, agents);
    (rest.is_empty() && !chosen.is_empty()).then_some(chosen)
}

/// "<names> to <task>".
fn task(text: &str, agents: &[Addressee]) -> Option<Spoken> {
    let (chosen, rest) = leading_names(text, agents);
    if chosen.is_empty() {
        return None;
    }
    let task = strip_word(rest, "to")?.trim();
    (!task.is_empty()).then(|| Spoken::Task {
        agents: chosen,
        task: task.to_owned(),
    })
}

/// The agents named at the start of `text`, each once, and what follows them.
fn leading_names<'a>(text: &'a str, agents: &[Addressee]) -> (Vec<AgentId>, &'a str) {
    let mut chosen: Vec<AgentId> = Vec::new();
    let mut rest = text.trim_start();
    while let Some((agent, len)) = named(rest, agents) {
        if !chosen.contains(&agent.id) {
            chosen.push(agent.id.clone());
        }
        rest = rest
            .get(len..)
            .unwrap_or_default()
            .trim_start_matches(|c: char| c == ',' || c.is_whitespace());
        if let Some(after) = strip_word(rest, "and").or_else(|| strip_word(rest, "&")) {
            rest = after.trim_start();
        }
    }
    (chosen, rest)
}

/// `text` after `word` at its start, in any case, when `word` is a whole word there.
fn strip_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let head = text.get(..word.len())?;
    if !head.eq_ignore_ascii_case(word) {
        return None;
    }
    let after = text.get(word.len()..)?;
    (after.is_empty() || after.starts_with(char::is_whitespace)).then_some(after)
}
