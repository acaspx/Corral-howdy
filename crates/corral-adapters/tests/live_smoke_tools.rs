//! The nightly live check's tool call (TP-SMOKE-05; EV-PROV-01; closes TP-TOOL-15's aim). Each
//! provider's agent is given Corral's real `fs.read` over a temporary folder holding one file,
//! and asked to read it and reply with the word in it: a real tool exchange through the same agent
//! loop the app uses, every night, so a difference between a provider's docs and what it really
//! sends fails here and not in the app. What passes is decided offline, here.

use corral_adapters::smoke::{
    SMOKE_RUN_CAP_MICRO_USD, TOOL_FILE, TOOL_FILE_TEXT, TOOL_PROMPT, TOOL_WORD, judge_tool,
};
use corral_core::domain::ActionClass;
use corral_core::event::*;
use corral_core::ids::{RunId, SpanId, ToolCallId};
use serde_json::json;

fn event(seq: u64, body: EventBody) -> Event {
    Event {
        run_id: RunId::from("r1"),
        seq,
        ts: 1_000 + seq,
        span_id: SpanId::from("s1"),
        parent_span_id: None,
        body,
    }
}

fn run(bodies: Vec<EventBody>) -> Vec<Event> {
    bodies
        .into_iter()
        .enumerate()
        .map(|(n, body)| event(n as u64 + 1, body))
        .collect()
}

fn turn() -> EventBody {
    EventBody::ModelRequest(ModelRequest {
        provider: "xai".into(),
        model: "grok-4.7".into(),
    })
}

fn asked(tool: &str, id: &str) -> EventBody {
    EventBody::ToolRequested(ToolRequested {
        tool_call_id: ToolCallId::from(id),
        tool: tool.into(),
        action_class: ActionClass::ReadLocal,
        args: json!({"path": TOOL_FILE}),
    })
}

fn result(id: &str, ok: bool) -> EventBody {
    EventBody::ToolResult(ToolResult {
        tool_call_id: ToolCallId::from(id),
        ok,
        output: json!(TOOL_FILE_TEXT),
    })
}

fn answered(text: &str) -> EventBody {
    EventBody::ModelResponse(ModelResponse {
        text: text.into(),
        finish_reason: Some("end_turn".into()),
    })
}

fn usage() -> EventBody {
    EventBody::UsageReported(UsageReported {
        input_tokens: 300,
        output_tokens: 20,
        cost_micro_usd: 400,
    })
}

fn completed() -> EventBody {
    EventBody::RunCompleted(RunCompleted { summary: None })
}

/// A run that read the file once and answered with the word.
fn good(answer: &str) -> Vec<EventBody> {
    vec![
        turn(),
        usage(),
        asked("fs.read", "t1"),
        result("t1", true),
        turn(),
        answered(answer),
        usage(),
        completed(),
    ]
}

#[test]
fn tp_smoke_05_a_run_that_read_the_file_once_and_answered_with_its_word_passes() {
    let outcome = judge_tool(&run(good(&format!("The word is {TOOL_WORD}.")))).expect("passes");
    assert_eq!(outcome.input_tokens, 600);
    assert_eq!(outcome.cost_micro_usd, 800);
}

#[test]
fn tp_smoke_05_the_word_counts_whatever_its_case() {
    assert!(judge_tool(&run(good(&TOOL_WORD.to_uppercase()))).is_ok());
}

#[test]
fn tp_smoke_05_a_run_that_never_called_the_tool_fails() {
    let events = run(vec![
        turn(),
        answered(&format!("I guess {TOOL_WORD}.")),
        usage(),
        completed(),
    ]);
    let why = judge_tool(&events).expect_err("fails");
    assert!(why.contains("fs.read"), "{why}");
}

#[test]
fn tp_smoke_05_calling_it_more_than_once_fails() {
    let mut bodies = good(TOOL_WORD);
    bodies.insert(4, asked("fs.read", "t2"));
    bodies.insert(5, result("t2", true));
    let why = judge_tool(&run(bodies)).expect_err("fails");
    assert!(why.contains("2"), "{why}");
}

#[test]
fn tp_smoke_05_a_tool_that_failed_fails() {
    let mut bodies = good(TOOL_WORD);
    bodies[3] = result("t1", false);
    assert!(judge_tool(&run(bodies)).is_err());
}

#[test]
fn tp_smoke_05_another_tool_fails() {
    let mut bodies = good(TOOL_WORD);
    bodies[2] = asked("fs.write", "t1");
    assert!(judge_tool(&run(bodies)).is_err());
}

#[test]
fn tp_smoke_05_an_answer_without_the_word_fails() {
    let why = judge_tool(&run(good("I read the file."))).expect_err("fails");
    assert!(why.contains(TOOL_WORD), "{why}");
}

#[test]
fn tp_smoke_05_what_fails_a_short_task_fails_this_too() {
    let mut bodies = good(TOOL_WORD);
    bodies.retain(|b| !matches!(b, EventBody::UsageReported(_)));
    assert!(judge_tool(&run(bodies)).is_err(), "no usage");
    let mut bodies = good(TOOL_WORD);
    bodies.push(turn());
    assert!(judge_tool(&run(bodies)).is_err(), "events after the end");
}

#[test]
fn tp_smoke_05_the_task_is_short_and_the_word_only_in_the_file() {
    assert!(TOOL_FILE_TEXT.contains(TOOL_WORD));
    assert!(
        !TOOL_PROMPT
            .to_lowercase()
            .contains(&TOOL_WORD.to_lowercase()),
        "the model has to read the file to know it"
    );
    assert!(TOOL_PROMPT.contains(TOOL_FILE));
    assert!(TOOL_PROMPT.len() < 200);
    assert_eq!(SMOKE_RUN_CAP_MICRO_USD, 50_000, "the same 5-cent cap");
}
