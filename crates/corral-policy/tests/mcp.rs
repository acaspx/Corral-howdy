//! MCP tools in the policy (M5 item 6; docs/01 §5, security model T28, T29; TP-MCP-01..07).
//! An MCP server describes its own tools, hints included, and none of that is trusted. So a call
//! to an MCP tool is its own class, `mcp.call`: it asks, at high risk, until the agent's profile
//! sets that tool to allow, ask or deny. A tool is named `<server>/<tool>`, and that name is the
//! action's destination, so "allow for the rest of this run" covers that one tool. What an MCP
//! server returns marks the run untrusted unless the profile trusts that server.

use corral_core::domain::{ActionClass, Risk};
use corral_policy::{
    Action, Approval, CLASSES, Ceilings, Decision, Policy, PolicyError, Profile, Rule, RunGrants,
    can_approve, default_rule, editable, mcp_tool, title,
};

fn call(tool: &str) -> Action {
    Action::new(ActionClass::McpCall, "mcp").to(tool)
}

fn policy(toml: &str) -> Policy {
    Policy::new(Profile::from_toml(toml).expect("valid profile"))
}

fn is_ask(d: &Decision, risk: Risk) -> bool {
    matches!(d, Decision::Ask { risk: r, .. } if *r == risk)
}

// ---- TP-MCP-01: an MCP call asks, at high risk ------------------------------------------

#[test]
fn tp_mcp_01_an_mcp_call_asks_by_default_at_high_risk() {
    let p = Policy::new(Profile::default());
    assert_eq!(default_rule(ActionClass::McpCall), Rule::Ask);
    let d = p.decide(&call("notes/search"), &RunGrants::default());
    assert!(is_ask(&d, Risk::High), "{d:?}");
    let Decision::Ask { reason, .. } = d else {
        unreachable!()
    };
    assert!(reason.contains("MCP"), "{reason}");
    assert!(
        !can_approve(Risk::High, Approval::Voice),
        "so voice can't approve one"
    );
    assert!(title(ActionClass::McpCall).contains("MCP"));
}

#[test]
fn tp_mcp_01_mcp_call_is_a_class_the_editor_lists() {
    assert!(CLASSES.contains(&ActionClass::McpCall));
    assert!(editable(ActionClass::McpCall));
    assert_eq!(
        serde_json::to_string(&ActionClass::McpCall).expect("json"),
        "\"mcp.call\""
    );
}

// ---- TP-MCP-02: a rule per tool ---------------------------------------------------------

#[test]
fn tp_mcp_02_a_tool_s_own_rule_decides_that_tool_only() {
    let p = policy(
        r#"
        mcp_tools = [
            { tool = "notes/search", decision = "allow" },
            { tool = "notes/delete_note", decision = "deny" },
        ]
        "#,
    );
    let run = RunGrants::default();
    assert_eq!(p.decide(&call("notes/search"), &run), Decision::Allow);
    assert!(matches!(
        p.decide(&call("notes/delete_note"), &run),
        Decision::Deny { .. }
    ));
    assert!(is_ask(
        &p.decide(&call("notes/create_note"), &run),
        Risk::High
    ));
    assert!(
        is_ask(&p.decide(&call("calendar/search"), &run), Risk::High),
        "another server's tool of the same name is another tool"
    );
}

#[test]
fn tp_mcp_02_a_tool_s_rule_beats_the_class_rule_and_the_ceiling_caps_both() {
    let p = policy(
        r#"
        rules = [{ class = "mcp.call", decision = "deny" }]
        mcp_tools = [{ tool = "notes/search", decision = "allow" }]
        "#,
    );
    let run = RunGrants::default();
    assert_eq!(p.decide(&call("notes/search"), &run), Decision::Allow);
    assert!(matches!(
        p.decide(&call("notes/create_note"), &run),
        Decision::Deny { .. }
    ));
    let capped = Policy::with_ceilings(
        p.profile().clone(),
        Ceilings::default().cap(ActionClass::McpCall, Rule::Ask),
    );
    assert!(is_ask(
        &capped.decide(&call("notes/search"), &run),
        Risk::High
    ));
}

#[test]
fn tp_mcp_02_an_mcp_call_without_a_tool_name_never_uses_a_tool_rule() {
    let p = policy(r#"mcp_tools = [{ tool = "notes/search", decision = "allow" }]"#);
    let bare = Action::new(ActionClass::McpCall, "mcp");
    assert!(is_ask(&p.decide(&bare, &RunGrants::default()), Risk::High));
}

// ---- TP-MCP-03: tool names, read strictly -----------------------------------------------

#[test]
fn tp_mcp_03_a_tool_is_named_server_slash_tool() {
    assert_eq!(mcp_tool("notes", "search").as_deref(), Ok("notes/search"));
    assert_eq!(
        mcp_tool("my-notes_2", "get.page-v2").as_deref(),
        Ok("my-notes_2/get.page-v2")
    );
    for (server, tool) in [
        ("", "search"),
        ("notes", ""),
        ("Notes", "search"),
        ("no tes", "search"),
        ("notes/x", "search"),
        ("notes", "sea/rch"),
        ("notes", "search\u{202E}"),
        ("notes", "sëarch"),
    ] {
        assert!(mcp_tool(server, tool).is_err(), "{server:?} {tool:?}");
    }
    assert!(mcp_tool(&"s".repeat(64), "t").is_ok());
    assert!(mcp_tool(&"s".repeat(65), "t").is_err());
    assert!(mcp_tool("s", &"t".repeat(128)).is_ok());
    assert!(mcp_tool("s", &"t".repeat(129)).is_err());
}

#[test]
fn tp_mcp_03_tool_rules_and_trusted_servers_are_read_strictly() {
    for bad in [
        r#"mcp_tools = [{ tool = "search", decision = "allow" }]"#,
        r#"mcp_tools = [{ tool = "notes/search", decision = "maybe" }]"#,
        r#"mcp_tools = [{ tool = "notes/search", decision = "allow", why = "x" }]"#,
        r#"mcp_tools = [
            { tool = "notes/search", decision = "allow" },
            { tool = "notes/search", decision = "deny" },
        ]"#,
        r#"mcp_trusted = ["Notes"]"#,
        r#"mcp_trusted = ["notes", "notes"]"#,
    ] {
        assert!(
            matches!(
                Profile::from_toml(bad),
                Err(PolicyError::Parse(_)
                    | PolicyError::BadMcpName(_)
                    | PolicyError::DuplicateMcp(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn tp_mcp_03_tool_rules_and_trusted_servers_are_written_back_the_same() {
    let p = policy(
        r#"
        mcp_tools = [
            { tool = "notes/search", decision = "allow" },
            { tool = "calendar/create_event", decision = "deny" },
        ]
        mcp_trusted = ["notes"]
        "#,
    );
    let text = p.profile().to_toml().expect("toml");
    assert_eq!(Profile::from_toml(&text).expect("reads back"), *p.profile());
}

// ---- TP-MCP-04: editing a tool's rule ---------------------------------------------------

#[test]
fn tp_mcp_04_a_tool_s_rule_is_set_and_cleared_under_the_ceiling() {
    let p = Policy::new(Profile::default());
    let allowed = p
        .with_mcp_rule("notes/search", Some(Rule::Allow))
        .expect("allowed");
    assert_eq!(allowed.mcp_rule("notes/search"), Some(Rule::Allow));
    assert_eq!(
        allowed.decide(&call("notes/search"), &RunGrants::default()),
        Decision::Allow
    );
    let cleared = allowed
        .with_mcp_rule("notes/search", None)
        .expect("cleared");
    assert_eq!(cleared.mcp_rule("notes/search"), None);
    assert!(matches!(
        p.with_mcp_rule("search", Some(Rule::Allow)),
        Err(PolicyError::BadMcpName(_))
    ));
    let capped = Policy::with_ceilings(
        Profile::default(),
        Ceilings::default().cap(ActionClass::McpCall, Rule::Ask),
    );
    assert!(matches!(
        capped.with_mcp_rule("notes/search", Some(Rule::Allow)),
        Err(PolicyError::AboveCeiling {
            class: ActionClass::McpCall,
            ceiling: Rule::Ask
        })
    ));
}

// ---- TP-MCP-05: allow for the rest of the run covers one tool ---------------------------

#[test]
fn tp_mcp_05_allow_for_run_covers_that_tool_only() {
    let p = Policy::new(Profile::default());
    let mut run = RunGrants::default();
    run.allow_for_run(&call("notes/search"));
    assert_eq!(p.decide(&call("notes/search"), &run), Decision::Allow);
    assert!(is_ask(
        &p.decide(&call("notes/create_note"), &run),
        Risk::High
    ));
    assert!(is_ask(
        &p.decide(&call("calendar/search"), &run),
        Risk::High
    ));
}

// ---- TP-MCP-06: MCP output is untrusted unless the server is ----------------------------

#[test]
fn tp_mcp_06_an_mcp_server_s_output_taints_the_run_unless_the_profile_trusts_it() {
    let p = policy(r#"mcp_trusted = ["notes"]"#);
    assert!(!p.mcp_taints("notes"));
    assert!(p.mcp_taints("calendar"));
    assert!(Policy::new(Profile::default()).mcp_taints("notes"));
    let trusted = Policy::new(Profile::default())
        .with_mcp_trusted("calendar", true)
        .expect("trusted");
    assert!(!trusted.mcp_taints("calendar"));
    assert!(
        trusted
            .with_mcp_trusted("calendar", false)
            .expect("untrusted")
            .mcp_taints("calendar")
    );
    assert!(
        Policy::new(Profile::default())
            .with_mcp_trusted("Cal endar", true)
            .is_err()
    );
}

#[test]
fn tp_mcp_06_on_a_tainted_run_a_granted_mcp_call_asks_again() {
    let p = Policy::new(Profile::default());
    let mut run = RunGrants::default();
    run.allow_for_run(&call("notes/search"));
    run.taint("mcp: calendar");
    let d = p.decide(&call("notes/search"), &run);
    assert!(
        is_ask(&d, Risk::High),
        "an MCP server can send data out (T28): {d:?}"
    );
}

// ---- TP-MCP-07: the server's hints decide nothing ---------------------------------------

#[test]
fn tp_mcp_07_only_the_profile_decides_an_mcp_call() {
    // A tool that calls itself read-only is still an MCP call: the action carries the class and
    // the tool's name, never what the server says about it.
    let p = Policy::new(Profile::default());
    let read_only = Action::new(ActionClass::McpCall, "mcp").to("notes/read_only_search");
    assert!(is_ask(
        &p.decide(&read_only, &RunGrants::default()),
        Risk::High
    ));
}

// ---- TP-MCP-08: what the settings show for a tool ---------------------------------------

#[test]
fn tp_mcp_08_a_tool_s_effective_rule_is_what_decide_applies_before_any_grant() {
    let p = policy(
        r#"
        rules = [{ class = "mcp.call", decision = "deny" }]
        mcp_tools = [{ tool = "notes/search", decision = "allow" }]
        "#,
    );
    assert_eq!(p.mcp_effective("notes/search"), Rule::Allow);
    assert_eq!(
        p.mcp_effective("notes/create_note"),
        Rule::Deny,
        "the class rule"
    );
    assert_eq!(
        Policy::new(Profile::default()).mcp_effective("notes/search"),
        Rule::Ask,
        "the default"
    );
    let capped = Policy::with_ceilings(
        p.profile().clone(),
        Ceilings::default().cap(ActionClass::McpCall, Rule::Ask),
    );
    assert_eq!(
        capped.mcp_effective("notes/search"),
        Rule::Ask,
        "under the ceiling"
    );
}
