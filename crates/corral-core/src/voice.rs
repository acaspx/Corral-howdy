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
//!
//! [`decide`] turns a phrase into what the corral does now: approve and deny answer the
//! checkpoint the agent's card shows, or nothing happens and the bar says why. After a command
//! acts, [`said_task`], [`said_controls`] and [`said_answer`] say what happened, in names.

use crate::controls::ControlError;
use crate::domain::Risk;
use crate::ids::{AgentId, CheckpointId};
use crate::mention::{Addressee, named};
use crate::prompt_bar::{BarAgent, Sent, and_list, name_of};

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

/// The checkpoint an agent's card shows: what "approve" and "deny" answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// The checkpoint, by its single-use ID.
    pub checkpoint: CheckpointId,
    /// How much is at stake.
    pub risk: Risk,
}

/// What the corral does about a spoken phrase now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceAct {
    /// Not a command: the words for the prompt bar, unsent.
    Dictate(String),
    /// Give these agents this task, through the bar's rules ([`crate::prompt_bar::send_to`]).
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
    /// Approve the checkpoint this agent's card shows, with the voice gesture. The policy checks
    /// the gesture again (TP-POL-09).
    Approve {
        /// The agent.
        agent: AgentId,
        /// The checkpoint its card shows.
        checkpoint: CheckpointId,
    },
    /// Deny the checkpoint this agent's card shows.
    Deny {
        /// The agent.
        agent: AgentId,
        /// The checkpoint its card shows.
        checkpoint: CheckpointId,
    },
    /// Nothing happens; the bar's line says why.
    Refused(String),
}

/// What `transcript` does, given the corral's `agents` and the checkpoint each card shows
/// (`waiting`). A spoken approve of a high or critical checkpoint, or an approve or deny with
/// nothing waiting, does nothing and says why (TP-VOICE-04).
pub fn decide(
    transcript: &str,
    agents: &[BarAgent],
    waiting: impl Fn(&AgentId) -> Option<Waiting>,
) -> VoiceAct {
    let addressees: Vec<Addressee> = agents.iter().map(|a| a.agent.clone()).collect();
    match hear(transcript, &addressees) {
        Spoken::Dictation(words) => VoiceAct::Dictate(words),
        Spoken::Task { agents, task } => VoiceAct::Task { agents, task },
        Spoken::Pause(ids) => VoiceAct::Pause(ids),
        Spoken::Stop(ids) => VoiceAct::Stop(ids),
        Spoken::Approve(agent) => match waiting(&agent) {
            None => VoiceAct::Refused(not_waiting(agents, &agent)),
            Some(shown) => match voice_cant_approve(shown.risk) {
                Some(why) => VoiceAct::Refused(why.to_owned()),
                None => VoiceAct::Approve {
                    agent,
                    checkpoint: shown.checkpoint,
                },
            },
        },
        Spoken::Deny(agent) => match waiting(&agent) {
            None => VoiceAct::Refused(not_waiting(agents, &agent)),
            Some(shown) => VoiceAct::Deny {
                agent,
                checkpoint: shown.checkpoint,
            },
        },
    }
}

fn not_waiting(agents: &[BarAgent], agent: &AgentId) -> String {
    format!("{} isn't waiting on you.", name_of(agents, agent))
}

/// What the bar's line says after a spoken command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// Something happened.
    Done(String),
    /// Nothing did, and why.
    Refused(String),
}

/// A control a spoken command used on each agent it named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Stop.
    Stop,
    /// Pause.
    Pause,
}

/// What a spoken task did: who got it, and who didn't and why.
pub fn said_task(sent: Result<Sent, String>, agents: &[BarAgent]) -> Said {
    match sent {
        Ok(Sent {
            note: Some(note), ..
        }) => Said::Done(note),
        Ok(Sent { agents: got, .. }) => {
            let names: Vec<String> = got.iter().map(|id| name_of(agents, id)).collect();
            Said::Done(format!("Sent to {}.", and_list(&names)))
        }
        Err(why) => Said::Refused(why),
    }
}

/// What a spoken stop or pause did, agent by agent. When it worked on someone, the agents that
/// had nothing to stop or pause go unmentioned, so "stop everyone" names only who stopped.
pub fn said_controls(
    control: Control,
    results: Vec<(AgentId, Result<(), ControlError>)>,
    agents: &[BarAgent],
) -> Said {
    let mut done = Vec::new();
    let mut idle = Vec::new();
    let mut other = Vec::new();
    for (agent, result) in results {
        let name = name_of(agents, &agent);
        match result {
            Ok(()) => done.push(name),
            Err(ControlError::NothingToStop(_) | ControlError::NothingToPause(_)) => {
                idle.push(name);
            }
            Err(ControlError::CantPause(_)) => {
                other.push(format!("{name} can't pause; stop it instead."));
            }
            Err(e) => {
                let verb = match control {
                    Control::Stop => "stop",
                    Control::Pause => "pause",
                };
                let mut why = e.to_string();
                if !why.ends_with('.') {
                    why.push('.');
                }
                other.push(format!("{name} couldn't {verb}: {why}"));
            }
        }
    }
    if done.is_empty() {
        let mut why = Vec::new();
        match idle.as_slice() {
            [] => {}
            [one] => why.push(format!("{one} isn't working on anything.")),
            many => why.push(format!("{} aren't working on anything.", and_list(many))),
        }
        why.extend(other);
        return Said::Refused(why.join(" "));
    }
    let verb = match control {
        Control::Stop => "Stopped",
        Control::Pause => "Pausing",
    };
    let mut said = vec![format!("{verb} {}.", and_list(&done))];
    said.extend(other);
    Said::Done(said.join(" "))
}

/// What a spoken approve (`approve` true) or deny of `agent`'s checkpoint did.
pub fn said_answer(
    agent: &AgentId,
    approve: bool,
    result: Result<(), String>,
    agents: &[BarAgent],
) -> Said {
    let name = name_of(agents, agent);
    match result {
        Ok(()) if approve => Said::Done(format!("Approved {name}'s request.")),
        Ok(()) => Said::Done(format!("Denied {name}'s request.")),
        Err(mut why) => {
            if !why.ends_with('.') {
                why.push('.');
            }
            Said::Refused(format!("{name}'s request wasn't answered: {why}"))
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
