//! An approval that covers the call it announces (TP-POL-13, decided 2026-11-29; security model
//! T4, approval fatigue). Some calls only ask for permission: an ACP agent asks "may I edit
//! plan.md?" and then writes plan.md itself, through Corral. Approving such a call once also
//! approves the one call it announces: the next call of the same class to exactly the same
//! destination in that run, which uses the grant up. Everything else still asks: another
//! destination or class, a second call, a call with no destination, high and critical classes
//! (except a shell command, whose request shows the exact command), an edited or denied approval, a way out once the run is tainted, another permission request
//! (the identical one is already approved, TP-POL-08, and covers nothing more), and a new run.

use corral_core::domain::ActionClass;
use corral_policy::{Action, Approval, Gate, Policy, Profile, Scope, ToolCall, Verdict};
use serde_json::{Value, json};

/// The permission request, announcing a call of `class` to `destination`.
fn ask_for(class: ActionClass, destination: Option<&str>) -> ToolCall {
    let mut action = Action::new(class, "acp.edit").covering_next();
    if let Some(d) = destination {
        action = action.to(d);
    }
    ToolCall {
        action,
        args: json!({"title": "Edit", "locations": destination.into_iter().collect::<Vec<_>>()}),
    }
}

/// The call that carries it out.
fn effect(class: ActionClass, destination: Option<&str>, args: Value) -> ToolCall {
    let mut action = Action::new(class, "fs.write");
    if let Some(d) = destination {
        action = action.to(d);
    }
    ToolCall { action, args }
}

fn write(path: &str, content: &str) -> ToolCall {
    effect(
        ActionClass::WriteLocal,
        Some(path),
        json!({"path": path, "content": content}),
    )
}

fn gate() -> Gate {
    Gate::new(Policy::new(Profile::default()))
}

fn approve_once(gate: &Gate, call: ToolCall) {
    let Verdict::Ask(pending) = gate.check(call) else {
        panic!("asks first");
    };
    pending
        .approve(Approval::Click, Scope::Once)
        .expect("approved");
}

fn asks(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Ask(_))
}

#[test]
fn tp_pol_13_an_approved_request_covers_the_call_it_announces() {
    let g = gate();
    approve_once(&g, ask_for(ActionClass::WriteLocal, Some("/w/plan.md")));
    let Verdict::Allow(token) = g.check(write("/w/plan.md", "hello")) else {
        panic!("the announced write is allowed");
    };
    assert_eq!(token.call(), &write("/w/plan.md", "hello"));
}

#[test]
fn tp_pol_13_it_covers_one_call_only() {
    let g = gate();
    approve_once(&g, ask_for(ActionClass::WriteLocal, Some("/w/plan.md")));
    assert!(!asks(&g.check(write("/w/plan.md", "hello"))));
    assert!(
        asks(&g.check(write("/w/plan.md", "again"))),
        "a second write asks"
    );
}

#[test]
fn tp_pol_13_another_destination_or_class_asks() {
    let g = gate();
    approve_once(&g, ask_for(ActionClass::WriteLocal, Some("/w/plan.md")));
    assert!(
        asks(&g.check(write("/w/other.md", "hello"))),
        "another path"
    );
    assert!(
        asks(&g.check(write("/W/PLAN.md", "hello"))),
        "the destination must match exactly"
    );
    assert!(
        asks(&g.check(effect(
            ActionClass::ReadLocalOutside,
            Some("/w/plan.md"),
            json!({"path": "/w/plan.md"})
        ))),
        "another class"
    );
    // None of those used the grant up.
    assert!(!asks(&g.check(write("/w/plan.md", "hello"))));
}

#[test]
fn tp_pol_13_a_request_with_no_destination_covers_nothing() {
    let g = gate();
    approve_once(&g, ask_for(ActionClass::WriteLocal, None));
    assert!(asks(&g.check(effect(
        ActionClass::WriteLocal,
        None,
        json!({"content": "hello"})
    ))));
}

#[test]
fn tp_pol_13_an_approved_command_covers_exactly_that_command_once() {
    // Shell commands are high risk, but the request shows the exact command and starting it is
    // the same action, so it asks once (decided 2026-11-29).
    let g = gate();
    let start = |command: &str| {
        effect(
            ActionClass::ExecShell,
            Some(command),
            json!({"command": "/bin/sh", "args": ["-c", command]}),
        )
    };
    approve_once(&g, ask_for(ActionClass::ExecShell, Some("npm test")));
    assert!(asks(&g.check(start("npm test --watch"))), "another command");
    assert!(!asks(&g.check(start("npm test"))));
    assert!(asks(&g.check(start("npm test"))), "once");
}

#[test]
fn tp_pol_13_other_high_and_critical_requests_cover_nothing() {
    let g = gate();
    approve_once(&g, ask_for(ActionClass::DeleteLocal, Some("/w/plan.md")));
    assert!(asks(&g.check(effect(
        ActionClass::DeleteLocal,
        Some("/w/plan.md"),
        json!({"path": "/w/plan.md"})
    ))));
    approve_once(&g, ask_for(ActionClass::CommsSend, Some("me@example.test")));
    assert!(asks(&g.check(effect(
        ActionClass::CommsSend,
        Some("me@example.test"),
        json!({"to": "me@example.test"})
    ))));
}

#[test]
fn tp_pol_13_an_edited_or_denied_request_covers_nothing() {
    let g = gate();
    let Verdict::Ask(pending) = g.check(ask_for(ActionClass::WriteLocal, Some("/w/plan.md")))
    else {
        panic!("asks");
    };
    pending
        .approve_edited(
            Approval::Click,
            json!({"title": "Edit", "locations": ["/w/plan.md"]}),
            Some("/w/plan.md".into()),
        )
        .expect("approved");
    assert!(asks(&g.check(write("/w/plan.md", "hello"))), "edited");

    let Verdict::Ask(pending) = g.check(ask_for(ActionClass::WriteLocal, Some("/w/notes.md")))
    else {
        panic!("asks");
    };
    pending.deny();
    assert!(asks(&g.check(write("/w/notes.md", "hello"))), "denied");
}

#[test]
fn tp_pol_13_asking_again_adds_no_second_call() {
    let g = gate();
    approve_once(&g, ask_for(ActionClass::WriteLocal, Some("/w/plan.md")));
    // The identical request is the call already approved (TP-POL-08); it grants nothing more.
    assert!(!asks(
        &g.check(ask_for(ActionClass::WriteLocal, Some("/w/plan.md")))
    ));
    // A different request for the same file is the user's to decide, and doesn't use the grant.
    let mut other = ask_for(ActionClass::WriteLocal, Some("/w/plan.md"));
    other.args = json!({"title": "Replace plan.md", "locations": ["/w/plan.md"]});
    assert!(asks(&g.check(other)));
    assert!(!asks(&g.check(write("/w/plan.md", "hello"))));
    assert!(asks(&g.check(write("/w/plan.md", "again"))), "one write");
}

#[test]
fn tp_pol_13_a_way_out_asks_again_once_the_run_is_tainted() {
    let g = gate();
    let url = "https://unlisted.example/a";
    approve_once(&g, ask_for(ActionClass::NetReadUnlisted, Some(url)));
    g.taint("https://unlisted.example/page");
    assert!(asks(&g.check(effect(
        ActionClass::NetReadUnlisted,
        Some(url),
        json!({"url": url})
    ))));
}

#[test]
fn tp_pol_13_a_new_run_has_no_grant() {
    approve_once(
        &gate(),
        ask_for(ActionClass::WriteLocal, Some("/w/plan.md")),
    );
    assert!(asks(&gate().check(write("/w/plan.md", "hello"))));
}
