//! What a spoken phrase does (M6; TP-VOICE-02, TP-VOICE-04; ADR-018). Apple's on-device speech
//! engine turns push-to-talk into text in the Swift layer; the core alone decides what the text
//! does. A command is a verb at the very start and only agents the corral knows:
//! "stop Scout", "pause Scout and Grok", "stop everyone", "ask Scout to …", "deploy Scout and
//! Claude Code to …", "approve Scout", "deny Scout". Anything else, including a command with a
//! name it doesn't know, is dictation: the words go to the prompt bar, unsent, so a misheard name
//! never acts. A spoken approve reaches the policy as voice, which can't approve a high or
//! critical action; the refusal says what to do instead.

use corral_core::domain::Risk;
use corral_core::ids::AgentId;
use corral_core::mention::Addressee;
use corral_core::voice::{Spoken, hear, understood, voice_cant_approve};

fn agent(id: &str, name: &str) -> Addressee {
    Addressee {
        id: AgentId::from(id),
        name: name.into(),
        shown: true,
    }
}

fn agents() -> Vec<Addressee> {
    vec![
        agent("scout", "Scout"),
        agent("grok", "Grok"),
        agent("claude-code", "Claude Code"),
    ]
}

fn ids(names: &[&str]) -> Vec<AgentId> {
    names.iter().map(|n| AgentId::from(*n)).collect()
}

fn dictation(text: &str) -> Spoken {
    Spoken::Dictation(text.into())
}

#[test]
fn tp_voice_02_stop_and_pause_name_agents_in_any_case_and_with_trailing_punctuation() {
    assert_eq!(
        hear("Stop Scout.", &agents()),
        Spoken::Stop(ids(&["scout"]))
    );
    assert_eq!(
        hear("pause scout", &agents()),
        Spoken::Pause(ids(&["scout"]))
    );
    assert_eq!(
        hear("Pause Scout and Grok", &agents()),
        Spoken::Pause(ids(&["scout", "grok"]))
    );
    assert_eq!(
        hear("stop Scout, Grok and Claude Code!", &agents()),
        Spoken::Stop(ids(&["scout", "grok", "claude-code"]))
    );
    assert_eq!(
        hear("stop Scout and scout", &agents()),
        Spoken::Stop(ids(&["scout"])),
        "each agent once"
    );
}

#[test]
fn tp_voice_02_everyone_means_every_agent() {
    let all = ids(&["scout", "grok", "claude-code"]);
    assert_eq!(hear("Stop everyone.", &agents()), Spoken::Stop(all.clone()));
    assert_eq!(hear("pause all", &agents()), Spoken::Pause(all.clone()));
    assert_eq!(hear("stop everybody", &agents()), Spoken::Stop(all));
}

#[test]
fn tp_voice_02_a_task_goes_to_the_agents_named_before_to() {
    assert_eq!(
        hear("Ask Scout to summarize the README", &agents()),
        Spoken::Task {
            agents: ids(&["scout"]),
            task: "summarize the README".into(),
        }
    );
    assert_eq!(
        hear(
            "deploy Grok and Claude Code to fix the failing tests.",
            &agents()
        ),
        Spoken::Task {
            agents: ids(&["grok", "claude-code"]),
            task: "fix the failing tests.".into(),
        }
    );
    assert_eq!(
        hear("tell claude code to write a haiku about tests", &agents()),
        Spoken::Task {
            agents: ids(&["claude-code"]),
            task: "write a haiku about tests".into(),
        },
        "a spoken name matches in any case"
    );
}

#[test]
fn tp_voice_02_approve_and_deny_name_one_agent() {
    assert_eq!(
        hear("Approve Scout.", &agents()),
        Spoken::Approve(AgentId::from("scout"))
    );
    assert_eq!(
        hear("deny grok", &agents()),
        Spoken::Deny(AgentId::from("grok"))
    );
    assert_eq!(
        hear("approve Scout and Grok", &agents()),
        dictation("approve Scout and Grok"),
        "one approval at a time"
    );
    assert_eq!(
        hear("approve everyone", &agents()),
        dictation("approve everyone")
    );
}

#[test]
fn tp_voice_02_a_name_it_doesnt_know_never_acts() {
    assert_eq!(hear("stop Bob", &agents()), dictation("stop Bob"));
    assert_eq!(
        hear("stop Scout and Bob", &agents()),
        dictation("stop Scout and Bob"),
        "one unknown name and nothing acts"
    );
    assert_eq!(
        hear("ask Bob to help", &agents()),
        dictation("ask Bob to help")
    );
}

#[test]
fn tp_voice_02_anything_else_is_dictation_for_the_prompt_bar() {
    assert_eq!(
        hear("  Summarize my inbox  ", &agents()),
        dictation("Summarize my inbox")
    );
    assert_eq!(
        hear("please stop Scout", &agents()),
        dictation("please stop Scout"),
        "a command only at the start"
    );
    assert_eq!(
        hear("ask Scout", &agents()),
        dictation("ask Scout"),
        "no task"
    );
    assert_eq!(hear("ask Scout to", &agents()), dictation("ask Scout to"));
    assert_eq!(hear("stop", &agents()), dictation("stop"), "no one named");
    assert_eq!(
        hear("stopwatch Scout", &agents()),
        dictation("stopwatch Scout"),
        "the verb is a whole word"
    );
    assert_eq!(hear("", &agents()), dictation(""));
}

#[test]
fn tp_voice_02_with_no_agents_everything_is_dictation() {
    assert_eq!(hear("stop everyone", &[]), dictation("stop everyone"));
}

#[test]
fn tp_voice_04_a_refused_voice_approval_says_what_to_do_instead() {
    let high = voice_cant_approve(Risk::High).expect("high can't be approved by voice");
    assert!(high.contains("Approve"), "{high}");
    let critical = voice_cant_approve(Risk::Critical).expect("nor critical");
    assert!(critical.contains("Touch ID"), "{critical}");
    assert_eq!(voice_cant_approve(Risk::Normal), None);
}

// ---- TP-VOICE-08: sound-alike names (decided 2026-11-30) -----------------------------------
// Apple's engine hears "Grok" as "grock" and "Claude" as "claw", "clot", "clog" or "clawed". A
// word that sounds like exactly one agent's name names it in stop, pause, deny and a task; the
// bar's line then says who was stopped, paused, denied or sent to. Approve still needs the name
// itself: deny only ever stops an action, approve lets one go ahead.

fn the_four() -> Vec<Addressee> {
    vec![
        agent("grok", "Grok"),
        agent("claude", "Claude"),
        agent("gpt", "GPT"),
        agent("claude-code", "Claude Code"),
    ]
}

#[test]
fn tp_voice_08_a_sound_alike_names_its_agent_in_stop_pause_and_a_task() {
    let four = the_four();
    assert_eq!(hear("stop grock", &four), Spoken::Stop(ids(&["grok"])));
    assert_eq!(
        hear("stop grock and claude code", &four),
        Spoken::Stop(ids(&["grok", "claude-code"]))
    );
    assert_eq!(
        hear("pause claw code", &four),
        Spoken::Pause(ids(&["claude-code"]))
    );
    assert_eq!(
        hear("pause clot and gpt", &four),
        Spoken::Pause(ids(&["claude", "gpt"]))
    );
    assert_eq!(
        hear("deploy clawed code to check the build", &four),
        Spoken::Task {
            agents: ids(&["claude-code"]),
            task: "check the build".into(),
        }
    );
    assert_eq!(
        hear("ask grock and gpt to review the poll request", &four),
        Spoken::Task {
            agents: ids(&["grok", "gpt"]),
            task: "review the poll request".into(),
        },
        "the task is kept as said"
    );
    assert_eq!(
        hear("paws grock", &four),
        Spoken::Pause(ids(&["grok"])),
        "paws sounds like pause"
    );
}

#[test]
fn tp_voice_08_deny_takes_a_sound_alike_and_approve_needs_the_name_itself() {
    let four = the_four();
    assert_eq!(hear("approve grock", &four), dictation("approve grock"));
    assert_eq!(
        hear("approve claw code", &four),
        dictation("approve claw code")
    );
    assert_eq!(
        hear("approve Grok", &four),
        Spoken::Approve(AgentId::from("grok"))
    );
    assert_eq!(
        hear("deny grock", &four),
        Spoken::Deny(AgentId::from("grok"))
    );
    assert_eq!(
        hear("deny clog code", &four),
        Spoken::Deny(AgentId::from("claude-code"))
    );
    assert_eq!(
        hear("deny grock and gpt", &four),
        dictation("deny grock and gpt"),
        "one agent"
    );
}

#[test]
fn tp_voice_08_a_word_that_isnt_close_or_sounds_like_two_agents_stays_dictation() {
    let four = the_four();
    for said in [
        "stop Bob",
        "stop crack",
        "stop gold",
        "stop gpd",
        "pause cloudy days",
    ] {
        assert_eq!(hear(said, &four), dictation(said), "{said}");
    }
    let twins = vec![agent("grok", "Grok"), agent("groq", "Groq")];
    assert_eq!(hear("stop grock", &twins), dictation("stop grock"));
    assert_eq!(
        hear("stop Groq", &twins),
        Spoken::Stop(ids(&["groq"])),
        "the name itself"
    );
}

#[test]
fn tp_voice_08_understood_is_the_phrase_with_its_sound_alikes_as_the_names() {
    let four = the_four();
    assert_eq!(
        understood("stop grock and claude code", &four),
        "stop Grok and claude code"
    );
    assert_eq!(understood("paws grock", &four), "pause Grok");
    assert_eq!(
        understood("pause clot and gpt", &four),
        "pause Claude and gpt"
    );
    assert_eq!(
        understood("deploy clawed code to check the build", &four),
        "deploy Claude Code to check the build"
    );
    assert_eq!(
        understood("ask grock to summarize the read", &four),
        "ask Grok to summarize the read",
        "a task's words are kept"
    );
    assert_eq!(understood("deny clog code", &four), "deny Claude Code");
    assert_eq!(
        understood("approve grock", &four),
        "approve grock",
        "not a command"
    );
    assert_eq!(understood("summarize grock", &four), "summarize grock");
}
