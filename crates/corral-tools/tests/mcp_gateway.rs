//! MCP tools through the gateway (M5 item 6; docs/01 §4–5, security model T28; TP-MCP-20..26).
//! A server's tools are registered as `mcp.call`, offered to the model under their wire names,
//! and decided per tool by `<server>/<tool>`: a call runs only from an `AllowToken`, like any
//! tool. What an untrusted server returns taints the run, and so does offering its tools at all,
//! since their descriptions are the server's words in the model's context: a run with an
//! untrusted server's tools starts tainted. These run against a fake server over a pipe.

use corral_core::domain::ActionClass;
use corral_policy::{Action, Gate, Policy, Profile, ToolCall, Verdict};
use corral_tools::mcp::{McpClient, ToolList, offer};
use corral_tools::{CheckpointDesk, GatewayError, IdSource, ToolError, ToolGateway, ToolRunner};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, duplex};

/// A connected client to a fake server named `server` offering `tools`, answering each call
/// with `answer(name, arguments)`, and the calls it got.
async fn server(
    server: &str,
    tools: Value,
    answer: fn(&str, &Value) -> Value,
) -> (Arc<McpClient>, ToolList, Arc<Mutex<Vec<String>>>) {
    let (client_end, server_end) = duplex(1 << 20);
    let (r, w) = tokio::io::split(client_end);
    let (sr, mut sw) = tokio::io::split(server_end);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(sr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let message: Value = serde_json::from_str(&line).expect("json");
            let Some(id) = message.get("id") else {
                continue;
            };
            let params = &message["params"];
            let result = match message["method"].as_str() {
                Some("initialize") => json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "fake", "version": "1"}
                }),
                Some("tools/list") => tools.clone(),
                Some("tools/call") => {
                    let name = params["name"].as_str().unwrap_or("").to_owned();
                    seen.lock().expect("calls").push(name.clone());
                    answer(&name, &params["arguments"])
                }
                _ => json!({}),
            };
            let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
            sw.write_all(format!("{reply}\n").as_bytes())
                .await
                .expect("write");
        }
    });
    let (client, _) = McpClient::connect(server, r, w).await.expect("handshake");
    let list = client.tools().await.expect("tools");
    (Arc::new(client), list, calls)
}

fn notes_tools() -> Value {
    json!({"tools": [
        {"name": "search", "description": "Search notes.",
         "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}}},
        {"name": "delete_note", "description": "Delete a note.", "inputSchema": {"type": "object"}},
        {"name": "fails", "inputSchema": {"type": "object"}},
    ]})
}

fn notes_answer(name: &str, args: &Value) -> Value {
    match name {
        "fails" => {
            json!({"isError": true, "content": [{"type": "text", "text": "Note not found."}]})
        }
        _ => json!({"content": [{"type": "text", "text": format!("{name}: {args}")}]}),
    }
}

fn policy(toml: &str) -> Policy {
    Policy::new(Profile::from_toml(toml).expect("profile"))
}

/// The call the runner would put to the gate for `name` with `args`.
fn call(gateway: &ToolGateway, name: &str, args: Value) -> ToolCall {
    let class = gateway.class_of(name).expect("registered");
    let mut action = Action::new(class, name);
    if let Some(destination) = gateway.destination_of(name, &args) {
        action = action.to(destination);
    }
    ToolCall { action, args }
}

async fn notes(toml: &str) -> (ToolGateway, Policy, Arc<Mutex<Vec<String>>>) {
    let (client, list, calls) = server("notes", notes_tools(), notes_answer).await;
    let policy = policy(toml);
    let mut gateway = ToolGateway::new();
    let skipped = offer(&mut gateway, client, &list, &policy);
    assert!(skipped.is_empty(), "{skipped:?}");
    (gateway, policy, calls)
}

fn ids() -> IdSource {
    Arc::new(|| "id".to_owned())
}

// ---- TP-MCP-20: offered as mcp.call ------------------------------------------------------

#[tokio::test]
async fn tp_mcp_20_a_server_s_tools_are_mcp_calls_offered_under_wire_names() {
    let (gateway, _, _) = notes("").await;
    let offered = gateway.offered();
    let names: Vec<&str> = offered.iter().map(|t| t.wire_name.as_str()).collect();
    assert_eq!(
        names,
        [
            "mcp_notes_delete_note",
            "mcp_notes_fails",
            "mcp_notes_search"
        ]
    );
    let search = offered
        .iter()
        .find(|t| t.wire_name == "mcp_notes_search")
        .expect("search");
    assert!(search.description.contains("Search notes."));
    assert!(
        search.description.contains("notes"),
        "says which server: {}",
        search.description
    );
    assert_eq!(search.parameters["properties"]["query"]["type"], "string");
    let name = gateway.from_wire("mcp_notes_search").expect("maps back");
    assert_eq!(gateway.class_of(name), Some(ActionClass::McpCall));
    assert_eq!(
        gateway
            .destination_of(name, &json!({"query": "x"}))
            .as_deref(),
        Some("notes/search"),
        "the tool's name, whatever the arguments"
    );
}

// ---- TP-MCP-21: decided per tool ---------------------------------------------------------

#[tokio::test]
async fn tp_mcp_21_each_tool_asks_runs_or_is_refused_by_its_own_rule() {
    let (gateway, policy, calls) = notes(
        r#"mcp_tools = [
            { tool = "notes/search", decision = "allow" },
            { tool = "notes/delete_note", decision = "deny" },
        ]"#,
    )
    .await;
    let gate = Gate::new(policy);
    let search = gateway
        .from_wire("mcp_notes_search")
        .expect("search")
        .to_owned();
    let Verdict::Allow(token) = gate.check(call(&gateway, &search, json!({"query": "trip"})))
    else {
        panic!("search is allowed");
    };
    let out = gateway.run(token).await.expect("ran");
    assert_eq!(out.for_model, r#"search: {"query":"trip"}"#);

    let delete = gateway
        .from_wire("mcp_notes_delete_note")
        .expect("delete")
        .to_owned();
    assert!(matches!(
        gate.check(call(&gateway, &delete, json!({}))),
        Verdict::Deny { .. }
    ));
    let fails = gateway
        .from_wire("mcp_notes_fails")
        .expect("fails")
        .to_owned();
    assert!(
        matches!(
            gate.check(call(&gateway, &fails, json!({}))),
            Verdict::Ask(_)
        ),
        "a tool without a rule asks"
    );
    assert_eq!(
        *calls.lock().expect("calls"),
        ["search"],
        "only the allowed call reached the server"
    );
}

// ---- TP-MCP-22: untrusted output ---------------------------------------------------------

#[tokio::test]
async fn tp_mcp_22_an_untrusted_server_s_output_taints_the_run_and_a_trusted_one_s_doesn_t() {
    for (toml, tainted) in [
        (
            r#"mcp_tools = [{ tool = "notes/search", decision = "allow" }]"#,
            true,
        ),
        (
            r#"mcp_tools = [{ tool = "notes/search", decision = "allow" }]
               mcp_trusted = ["notes"]"#,
            false,
        ),
    ] {
        let (gateway, policy, _) = notes(toml).await;
        let gate = Gate::new(policy);
        let search = gateway
            .from_wire("mcp_notes_search")
            .expect("search")
            .to_owned();
        let Verdict::Allow(token) = gate.check(call(&gateway, &search, json!({}))) else {
            panic!("allowed");
        };
        gateway.run(token).await.expect("ran");
        assert_eq!(gate.tainted_by().is_some(), tainted, "{toml}");
    }
}

// ---- TP-MCP-23: offering an untrusted server's tools taints the run from the start -------

#[tokio::test]
async fn tp_mcp_23_a_run_with_an_untrusted_server_s_tools_starts_tainted() {
    let (gateway, policy, _) = notes("").await;
    let runner = ToolRunner::new(
        policy,
        Arc::new(gateway),
        Arc::new(CheckpointDesk::default()),
        ids(),
    );
    let source = runner.tainted_by().expect("tainted before any call");
    assert!(source.contains("notes"), "{source}");

    let (gateway, policy, _) = notes(r#"mcp_trusted = ["notes"]"#).await;
    let runner = ToolRunner::new(
        policy,
        Arc::new(gateway),
        Arc::new(CheckpointDesk::default()),
        ids(),
    );
    assert_eq!(runner.tainted_by(), None, "a trusted server's tools don't");

    let runner = ToolRunner::new(
        Policy::new(Profile::default()),
        Arc::new(ToolGateway::new()),
        Arc::new(CheckpointDesk::default()),
        ids(),
    );
    assert_eq!(
        runner.tainted_by(),
        None,
        "nor does a run without MCP tools"
    );
}

// ---- TP-MCP-24..25: arguments and errors -------------------------------------------------

#[tokio::test]
async fn tp_mcp_24_arguments_that_aren_t_an_object_never_reach_the_server() {
    let (gateway, _, calls) = notes("").await;
    let open = Gate::new(policy(
        r#"mcp_tools = [{ tool = "notes/search", decision = "allow" }]"#,
    ));
    let search = gateway
        .from_wire("mcp_notes_search")
        .expect("search")
        .to_owned();
    let Verdict::Allow(token) = open.check(call(&gateway, &search, json!("trip"))) else {
        panic!("allowed");
    };
    assert!(matches!(
        gateway.run(token).await,
        Err(GatewayError::Tool(ToolError::BadArgs(_)))
    ));
    assert!(calls.lock().expect("calls").is_empty());
}

#[tokio::test]
async fn tp_mcp_25_a_tool_s_own_error_reaches_the_model_as_a_failure() {
    let (gateway, _, _) = notes("").await;
    let open = Gate::new(policy(
        r#"mcp_tools = [{ tool = "notes/fails", decision = "allow" }]"#,
    ));
    let fails = gateway
        .from_wire("mcp_notes_fails")
        .expect("fails")
        .to_owned();
    let Verdict::Allow(token) = open.check(call(&gateway, &fails, json!({}))) else {
        panic!("allowed");
    };
    assert_eq!(
        gateway.run(token).await,
        Err(GatewayError::Tool(ToolError::Failed(
            "Note not found.".into()
        )))
    );
}

// ---- TP-MCP-26: tools that can't be offered ----------------------------------------------

#[tokio::test]
async fn tp_mcp_26_a_tool_whose_wire_name_is_too_long_or_taken_is_left_out_and_said() {
    let long = "s".repeat(60);
    let (client, list, _) = server(
        &long,
        json!({"tools": [{"name": "search", "inputSchema": {"type": "object"}}]}),
        notes_answer,
    )
    .await;
    let mut gateway = ToolGateway::new();
    let skipped = offer(&mut gateway, client, &list, &policy(""));
    assert!(gateway.offered().is_empty());
    assert_eq!(skipped.len(), 1, "{skipped:?}");

    let (client, list, _) = server(
        "notes",
        json!({"tools": [
            {"name": "a.b", "inputSchema": {"type": "object"}},
            {"name": "a_b", "inputSchema": {"type": "object"}},
        ]}),
        notes_answer,
    )
    .await;
    let mut gateway = ToolGateway::new();
    let skipped = offer(&mut gateway, client, &list, &policy(""));
    assert_eq!(gateway.offered().len(), 1);
    assert_eq!(skipped.len(), 1, "{skipped:?}");
}
