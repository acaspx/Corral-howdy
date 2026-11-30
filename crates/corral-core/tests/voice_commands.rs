//! What the corral does with what push-to-talk heard (M6 item 3; TP-VOICE-01, 02, 04; ADR-018).
//! The core decides: a command acts on the agents it names, anything else is dictation for the
//! prompt bar. "approve Scout" and "deny Scout" answer the checkpoint Scout's card shows; with
//! nothing waiting there, or on a high or critical checkpoint for approve, nothing happens and
//! the bar says why. After a command acts, the bar's line says what happened, in names.

use corral_core::controls::ControlError;
use corral_core::domain::Risk;
use corral_core::ids::{AgentId, CheckpointId, RunId};
use corral_core::mention::Addressee;
use corral_core::prompt_bar::{BarAgent, BarStatus, Sent, send_to};
use corral_core::voice::{
    Control, Said, VoiceAct, Waiting, decide, said_answer, said_controls, said_task,
};

fn bar_agent(id: &str, name: &str, status: BarStatus) -> BarAgent {
    BarAgent {
        agent: Addressee {
            id: AgentId::from(id),
            name: name.into(),
            shown: true,
        },
        status,
    }
}

fn agents() -> Vec<BarAgent> {
    vec![
        bar_agent("scout", "Scout", BarStatus::NeedsYou),
        bar_agent("grok", "Grok", BarStatus::Ready),
        bar_agent("claude-code", "Claude Code", BarStatus::Working),
    ]
}

fn id(name: &str) -> AgentId {
    AgentId::from(name)
}

fn ids(names: &[&str]) -> Vec<AgentId> {
    names.iter().map(|n| id(n)).collect()
}

/// Scout waits on a checkpoint of `risk`; no one else waits on anything.
fn scout_waits(risk: Risk) -> impl Fn(&AgentId) -> Option<Waiting> {
    move |agent| {
        (agent.as_str() == "scout").then(|| Waiting {
            checkpoint: CheckpointId::from("cp-1"),
            risk,
        })
    }
}

fn nothing_waits(_: &AgentId) -> Option<Waiting> {
    None
}

#[test]
fn tp_voice_01_anything_but_a_command_is_dictation_for_the_bar() {
    assert_eq!(
        decide("  summarize the README  ", &agents(), nothing_waits),
        VoiceAct::Dictate("summarize the README".into())
    );
    assert_eq!(
        decide("stop Bob", &agents(), nothing_waits),
        VoiceAct::Dictate("stop Bob".into()),
        "a name the corral doesn't know never acts"
    );
}

#[test]
fn tp_voice_02_stop_pause_and_tasks_act_on_the_agents_named() {
    assert_eq!(
        decide("stop Scout and Grok", &agents(), nothing_waits),
        VoiceAct::Stop(ids(&["scout", "grok"]))
    );
    assert_eq!(
        decide("pause everyone", &agents(), nothing_waits),
        VoiceAct::Pause(ids(&["scout", "grok", "claude-code"]))
    );
    assert_eq!(
        decide("ask Grok to plan the trip", &agents(), nothing_waits),
        VoiceAct::Task {
            agents: ids(&["grok"]),
            task: "plan the trip".into(),
        }
    );
}

#[test]
fn tp_voice_02_approve_and_deny_answer_the_checkpoint_on_that_card() {
    assert_eq!(
        decide("approve Scout", &agents(), scout_waits(Risk::Normal)),
        VoiceAct::Approve {
            agent: id("scout"),
            checkpoint: CheckpointId::from("cp-1"),
        }
    );
    assert_eq!(
        decide("deny Scout", &agents(), scout_waits(Risk::Critical)),
        VoiceAct::Deny {
            agent: id("scout"),
            checkpoint: CheckpointId::from("cp-1"),
        },
        "voice can always deny"
    );
}

#[test]
fn tp_voice_02_approve_or_deny_with_nothing_waiting_does_nothing_and_says_so() {
    assert_eq!(
        decide("approve Grok", &agents(), scout_waits(Risk::Normal)),
        VoiceAct::Refused("Grok isn't waiting on you.".into())
    );
    assert_eq!(
        decide("deny Grok", &agents(), nothing_waits),
        VoiceAct::Refused("Grok isn't waiting on you.".into())
    );
}

#[test]
fn tp_voice_04_a_spoken_approve_of_a_high_or_critical_checkpoint_is_refused_and_explained() {
    let VoiceAct::Refused(high) = decide("approve Scout", &agents(), scout_waits(Risk::High))
    else {
        panic!("a high-risk approve by voice must not act");
    };
    assert!(high.contains("Click Approve"), "{high}");
    let VoiceAct::Refused(critical) =
        decide("approve Scout", &agents(), scout_waits(Risk::Critical))
    else {
        panic!("a critical approve by voice must not act");
    };
    assert!(critical.contains("Touch ID"), "{critical}");
}

#[test]
fn tp_voice_02_a_spoken_task_goes_to_the_agents_named_with_the_bar_s_rules() {
    let mut deployed = Vec::new();
    let sent = send_to(
        &ids(&["grok", "claude-code"]),
        "plan the trip",
        &agents(),
        |agent, task| {
            deployed.push((agent.clone(), task.to_owned()));
            if agent.as_str() == "claude-code" {
                Err(ControlError::Busy(agent.clone()))
            } else {
                Ok(RunId::from("run-1"))
            }
        },
    );
    assert_eq!(
        deployed,
        vec![
            (id("grok"), "plan the trip".to_owned()),
            (id("claude-code"), "plan the trip".to_owned())
        ]
    );
    assert_eq!(
        said_task(sent, &agents()),
        Said::Done("Sent to Grok. Claude Code is busy.".into())
    );
    let all = send_to(&ids(&["grok"]), "go", &agents(), |_, _| {
        Ok(RunId::from("run-2"))
    });
    assert_eq!(
        said_task(all, &agents()),
        Said::Done("Sent to Grok.".into())
    );
    let none = send_to(&ids(&["claude-code"]), "go", &agents(), |agent, _| {
        Err(ControlError::Busy(agent.clone()))
    });
    assert_eq!(
        said_task(none, &agents()),
        Said::Refused("Claude Code is busy.".into())
    );
}

#[test]
fn tp_voice_02_after_a_stop_or_pause_the_bar_says_what_happened_in_names() {
    let stopped = said_controls(
        Control::Stop,
        vec![
            (id("scout"), Ok(())),
            (id("grok"), Err(ControlError::NothingToStop(id("grok")))),
        ],
        &agents(),
    );
    assert_eq!(
        stopped,
        Said::Done("Stopped Scout.".into()),
        "with someone stopped, the idle ones go unmentioned (stop everyone)"
    );
    let idle = said_controls(
        Control::Stop,
        vec![
            (id("scout"), Err(ControlError::NothingToStop(id("scout")))),
            (id("grok"), Err(ControlError::NothingToStop(id("grok")))),
        ],
        &agents(),
    );
    assert_eq!(
        idle,
        Said::Refused("Scout and Grok aren't working on anything.".into())
    );
    let paused = said_controls(
        Control::Pause,
        vec![
            (id("scout"), Ok(())),
            (
                id("claude-code"),
                Err(ControlError::CantPause(id("claude-code"))),
            ),
        ],
        &agents(),
    );
    assert_eq!(
        paused,
        Said::Done("Pausing Scout. Claude Code can't pause; stop it instead.".into())
    );
    let one_idle = said_controls(
        Control::Pause,
        vec![(id("grok"), Err(ControlError::NothingToPause(id("grok"))))],
        &agents(),
    );
    assert_eq!(
        one_idle,
        Said::Refused("Grok isn't working on anything.".into())
    );
}

#[test]
fn tp_voice_02_after_an_answer_the_bar_says_whose_request_it_was() {
    assert_eq!(
        said_answer(&id("scout"), true, Ok(()), &agents()),
        Said::Done("Approved Scout's request.".into())
    );
    assert_eq!(
        said_answer(&id("scout"), false, Ok(()), &agents()),
        Said::Done("Denied Scout's request.".into())
    );
    assert_eq!(
        said_answer(
            &id("scout"),
            true,
            Err("the checkpoint was already answered".into()),
            &agents()
        ),
        Said::Refused(
            "Scout's request wasn't answered: the checkpoint was already answered.".into()
        )
    );
}

#[test]
fn a_sent_task_reports_like_the_bar() {
    // `Sent` is what the bar's own send returns, so the two report the same way.
    let sent = Ok(Sent {
        agents: ids(&["grok", "scout"]),
        note: None,
    });
    assert_eq!(
        said_task(sent, &agents()),
        Said::Done("Sent to Grok and Scout.".into())
    );
}
