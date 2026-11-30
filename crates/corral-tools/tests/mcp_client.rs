//! Corral's MCP client (M5 item 6; docs/01 §4, security model T28, T29; TP-MCP-10..17). Corral
//! connects MCP servers itself, never through a vendor's hosted connector (S3, R1). Everything a
//! server sends is untrusted: names are checked, descriptions and output are cleaned and capped,
//! lines are bounded, and a server's own requests get nothing from Corral. These run against a
//! fake server over an in-memory pipe.

use corral_tools::mcp::{
    MAX_DESCRIPTION, MAX_LINE, MAX_OUTPUT, MAX_TOOLS, McpClient, McpError, PROTOCOL_VERSION,
};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, duplex};

type Answer = Box<dyn Fn(&str, &Value) -> Option<Value> + Send + Sync>;

/// A fake MCP server: answers each request with `answer(method, params)` (`None` sends no answer),
/// and records every message the client sends.
struct Fake {
    seen: Arc<Mutex<Vec<Value>>>,
    to_client: Arc<tokio::sync::Mutex<tokio::io::WriteHalf<DuplexStream>>>,
}

impl Fake {
    /// Raw bytes to the client, as the server.
    async fn send(&self, bytes: &[u8]) {
        let mut out = self.to_client.lock().await;
        out.write_all(bytes).await.expect("write");
        out.flush().await.expect("flush");
    }

    /// Raw bytes to the client, as far as the client reads them: it stops reading at a line
    /// that's too long.
    async fn send_until_refused(&self, bytes: &[u8]) {
        let mut out = self.to_client.lock().await;
        // The client hanging up mid-line is the point.
        if out.write_all(bytes).await.is_ok() {
            let _ = out.flush().await;
        }
    }

    fn seen(&self) -> Vec<Value> {
        self.seen.lock().expect("seen").clone()
    }
}

fn initialize_result() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "notes-mcp", "version": "1.2.0"}
    })
}

/// A client connected to a fake server with `answer`, the handshake done.
async fn connect(answer: Answer) -> (McpClient, Fake) {
    let (client_end, server_end) = duplex(1 << 20);
    let (client_read, client_write) = tokio::io::split(client_end);
    let (server_read, server_write) = tokio::io::split(server_end);
    let fake = Fake {
        seen: Arc::new(Mutex::new(Vec::new())),
        to_client: Arc::new(tokio::sync::Mutex::new(server_write)),
    };
    let (seen, out) = (fake.seen.clone(), fake.to_client.clone());
    tokio::spawn(async move {
        let mut lines = BufReader::new(server_read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let message: Value = serde_json::from_str(&line).expect("the client sends JSON");
            seen.lock().expect("seen").push(message.clone());
            let (Some(id), Some(method)) = (message.get("id"), message["method"].as_str()) else {
                continue;
            };
            let result = if method == "initialize" {
                Some(initialize_result())
            } else {
                answer(method, &message["params"])
            };
            if let Some(result) = result {
                let reply = if result.get("__error").is_some() {
                    json!({"jsonrpc": "2.0", "id": id, "error": result["__error"]})
                } else {
                    json!({"jsonrpc": "2.0", "id": id, "result": result})
                };
                let mut out = out.lock().await;
                out.write_all(format!("{reply}\n").as_bytes())
                    .await
                    .expect("write");
                out.flush().await.expect("flush");
            }
        }
    });
    let (client, _) = McpClient::connect("notes", client_read, client_write)
        .await
        .expect("handshake");
    (client, fake)
}

fn tools(list: Value) -> Answer {
    Box::new(move |method, _| (method == "tools/list").then(|| list.clone()))
}

fn args(value: Value) -> Map<String, Value> {
    value.as_object().expect("object").clone()
}

// ---- TP-MCP-10: the handshake -------------------------------------------------------------

#[tokio::test]
async fn tp_mcp_10_corral_introduces_itself_and_offers_the_server_nothing() {
    let (client, fake) = connect(Box::new(|_, _| None)).await;
    let seen = fake.seen();
    let init = &seen[0];
    assert_eq!(init["method"], "initialize");
    assert_eq!(init["params"]["protocolVersion"], PROTOCOL_VERSION);
    assert_eq!(init["params"]["clientInfo"]["name"], "Corral");
    assert_eq!(
        init["params"]["capabilities"],
        json!({}),
        "no sampling, roots or elicitation: a server can't ask Corral for anything"
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    let seen = fake.seen();
    assert_eq!(seen[1]["method"], "notifications/initialized");
    assert!(seen[1].get("id").is_none(), "a notification");
    assert_eq!(client.server(), "notes");
}

#[tokio::test]
async fn tp_mcp_10_the_server_s_name_and_version_come_back_cleaned() {
    let (client_end, server_end) = duplex(1 << 16);
    let (r, w) = tokio::io::split(client_end);
    let (sr, mut sw) = tokio::io::split(server_end);
    tokio::spawn(async move {
        let mut lines = BufReader::new(sr).lines();
        let line = lines.next_line().await.expect("read").expect("a line");
        let id = serde_json::from_str::<Value>(&line).expect("json")["id"].clone();
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": {
            "protocolVersion": "2025-03-26",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "notes\u{202E}-mcp\n", "version": "1.0"}
        }});
        sw.write_all(format!("{reply}\n").as_bytes())
            .await
            .expect("write");
        while lines.next_line().await.is_ok_and(|l| l.is_some()) {}
    });
    let (_, info) = McpClient::connect("notes", r, w)
        .await
        .expect("an older version Corral speaks");
    assert_eq!(info.name, "notes-mcp");
    assert_eq!(info.protocol, "2025-03-26");
}

#[tokio::test]
async fn tp_mcp_11_a_server_on_a_protocol_corral_doesn_t_speak_is_refused() {
    let (client_end, server_end) = duplex(1 << 16);
    let (r, w) = tokio::io::split(client_end);
    let (sr, mut sw) = tokio::io::split(server_end);
    tokio::spawn(async move {
        let mut lines = BufReader::new(sr).lines();
        let line = lines.next_line().await.expect("read").expect("a line");
        let id = serde_json::from_str::<Value>(&line).expect("json")["id"].clone();
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": {
            "protocolVersion": "1999-01-01", "capabilities": {}, "serverInfo": {"name": "x", "version": "1"}
        }});
        sw.write_all(format!("{reply}\n").as_bytes())
            .await
            .expect("write");
        while lines.next_line().await.is_ok_and(|l| l.is_some()) {}
    });
    assert!(matches!(
        McpClient::connect("notes", r, w).await,
        Err(McpError::Protocol(_))
    ));
}

// ---- TP-MCP-12: the tools a server offers ------------------------------------------------

#[tokio::test]
async fn tp_mcp_12_tools_are_named_server_slash_tool_and_bad_names_are_left_out() {
    let (client, _) = connect(tools(json!({"tools": [
        {"name": "search", "description": "Search notes.", "inputSchema": {"type": "object"},
         "annotations": {"readOnlyHint": true}},
        {"name": "delete note", "inputSchema": {"type": "object"}},
        {"name": "create_note", "inputSchema": {"type": "object", "properties": {"title": {"type": "string"}}}},
        {"name": "no_schema"},
    ]})))
    .await;
    let list = client.tools().await.expect("tools");
    let ids: Vec<&str> = list.tools.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["notes/search", "notes/create_note"]);
    assert_eq!(list.tools[0].name, "search");
    assert_eq!(list.tools[0].description, "Search notes.");
    assert_eq!(
        list.tools[0].read_only_hint,
        Some(true),
        "kept as a hint for the settings"
    );
    assert_eq!(list.tools[1].read_only_hint, None);
    assert_eq!(list.skipped.len(), 2, "{:?}", list.skipped);
}

#[tokio::test]
async fn tp_mcp_12_descriptions_are_cleaned_and_capped() {
    let long = "a".repeat(MAX_DESCRIPTION + 100);
    let (client, _) = connect(tools(json!({"tools": [
        {"name": "search", "description": "Search\u{202E} notes.\u{0007}", "inputSchema": {"type": "object"}},
        {"name": "long", "description": long, "inputSchema": {"type": "object"}},
    ]})))
    .await;
    let list = client.tools().await.expect("tools");
    assert_eq!(list.tools[0].description, "Search notes.");
    assert_eq!(list.tools[1].description.chars().count(), MAX_DESCRIPTION);
}

#[tokio::test]
async fn tp_mcp_12_pages_are_followed_and_the_list_is_capped() {
    let (client, _) = connect(Box::new(|method, params| {
        if method != "tools/list" {
            return None;
        }
        let page: usize = params
            .get("cursor")
            .and_then(Value::as_str)
            .map_or(0, |c| c.parse().expect("cursor"));
        let tools: Vec<Value> = (0..100)
            .map(|i| json!({"name": format!("t{}", page * 100 + i), "inputSchema": {"type": "object"}}))
            .collect();
        Some(json!({"tools": tools, "nextCursor": (page + 1).to_string()}))
    }))
    .await;
    let list = client.tools().await.expect("tools");
    assert_eq!(
        list.tools.len(),
        MAX_TOOLS,
        "never more than the cap, even from an endless list"
    );
    assert_eq!(
        list.tools[100].id, "notes/t100",
        "the second page followed the first"
    );
    assert!(!list.skipped.is_empty(), "the cap is said");
}

// ---- TP-MCP-13: calling a tool -----------------------------------------------------------

#[tokio::test]
async fn tp_mcp_13_a_call_sends_the_tool_s_name_and_arguments_and_reads_its_text() {
    let (client, fake) = connect(Box::new(|method, params| {
        (method == "tools/call").then(|| {
            assert_eq!(params["name"], "search");
            json!({"content": [
                {"type": "text", "text": "Two notes match."},
                {"type": "image", "data": "aGk=", "mimeType": "image/png"},
                {"type": "text", "text": "Groceries\u{202E}, Trip"},
            ]})
        })
    }))
    .await;
    let out = client
        .call("search", args(json!({"query": "trip"})))
        .await
        .expect("call");
    assert!(!out.is_error);
    assert_eq!(
        out.text,
        "Two notes match.\n[an image Corral doesn't pass on]\nGroceries, Trip"
    );
    let call = fake
        .seen()
        .into_iter()
        .find(|m| m["method"] == "tools/call")
        .expect("sent");
    assert_eq!(call["params"]["arguments"], json!({"query": "trip"}));
}

#[tokio::test]
async fn tp_mcp_13_a_tool_s_error_is_its_output_and_a_server_error_is_an_error() {
    let (client, _) = connect(Box::new(|method, params| {
        match (method, params["name"].as_str()) {
            ("tools/call", Some("flaky")) => Some(
                json!({"isError": true, "content": [{"type": "text", "text": "Note not found."}]}),
            ),
            ("tools/call", _) => {
                Some(json!({"__error": {"code": -32602, "message": "Unknown tool"}}))
            }
            _ => None,
        }
    }))
    .await;
    let out = client
        .call("flaky", Map::new())
        .await
        .expect("a tool error is output");
    assert!(out.is_error);
    assert_eq!(out.text, "Note not found.");
    assert!(matches!(
        client.call("nope", Map::new()).await,
        Err(McpError::Server { code: -32602, .. })
    ));
}

#[tokio::test]
async fn tp_mcp_13_output_is_capped_and_structured_content_is_read_when_there_is_no_text() {
    let (client, _) = connect(Box::new(|method, params| {
        match (method, params["name"].as_str()) {
            ("tools/call", Some("big")) => {
                Some(json!({"content": [{"type": "text", "text": "b".repeat(MAX_OUTPUT + 10)}]}))
            }
            ("tools/call", _) => Some(json!({"content": [], "structuredContent": {"count": 2}})),
            _ => None,
        }
    }))
    .await;
    let big = client.call("big", Map::new()).await.expect("call");
    assert_eq!(big.text.chars().count(), MAX_OUTPUT);
    assert!(big.truncated);
    let structured = client.call("count", Map::new()).await.expect("call");
    assert_eq!(structured.text, r#"{"count":2}"#);
}

#[tokio::test]
async fn tp_mcp_13_a_tool_name_corral_wouldn_t_offer_is_never_sent() {
    let (client, fake) = connect(Box::new(|_, _| Some(json!({"content": []})))).await;
    assert!(matches!(
        client.call("sea/rch", Map::new()).await,
        Err(McpError::BadName(_))
    ));
    assert!(!fake.seen().iter().any(|m| m["method"] == "tools/call"));
}

// ---- TP-MCP-14: what the server asks of Corral -------------------------------------------

#[tokio::test]
async fn tp_mcp_14_a_server_s_requests_get_nothing_but_ping_and_the_session_goes_on() {
    let (client, fake) = connect(tools(
        json!({"tools": [{"name": "search", "inputSchema": {"type": "object"}}]}),
    ))
    .await;
    fake.send(b"{\"jsonrpc\":\"2.0\",\"id\":\"s1\",\"method\":\"sampling/createMessage\",\"params\":{}}\n").await;
    fake.send(b"{\"jsonrpc\":\"2.0\",\"id\":\"s2\",\"method\":\"roots/list\"}\n")
        .await;
    fake.send(b"{\"jsonrpc\":\"2.0\",\"id\":\"s3\",\"method\":\"ping\"}\n")
        .await;
    fake.send(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}\n")
        .await;
    assert_eq!(client.tools().await.expect("still talking").tools.len(), 1);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let answers: Vec<Value> = fake
        .seen()
        .into_iter()
        .filter(|m| m.get("method").is_none())
        .collect();
    let by_id = |id: &str| {
        answers
            .iter()
            .find(|m| m["id"] == id)
            .cloned()
            .expect("answered")
    };
    assert_eq!(by_id("s1")["error"]["code"], -32601);
    assert_eq!(by_id("s2")["error"]["code"], -32601);
    assert_eq!(by_id("s3")["result"], json!({}));
}

// ---- TP-MCP-15: a server that breaks the protocol ----------------------------------------

#[tokio::test]
async fn tp_mcp_15_a_line_that_isn_t_json_rpc_ends_the_session() {
    let (client, fake) = connect(Box::new(|_, _| None)).await;
    fake.send(b"hello, I am not JSON\n").await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(matches!(
        client.tools().await,
        Err(McpError::Protocol(_) | McpError::Closed)
    ));
}

#[tokio::test]
async fn tp_mcp_15_a_line_over_the_limit_ends_the_session() {
    let (client, fake) = connect(Box::new(|_, _| None)).await;
    let pending = tokio::spawn(async move { client.tools().await });
    let mut huge = vec![b'x'; MAX_LINE + 10];
    huge.push(b'\n');
    fake.send_until_refused(&huge).await;
    assert!(matches!(
        pending.await.expect("join"),
        Err(McpError::Protocol(_))
    ));
}

// ---- TP-MCP-16: a call that never answers ------------------------------------------------

#[tokio::test]
async fn tp_mcp_16_a_call_with_no_answer_times_out() {
    let (client, _) = connect(Box::new(|_, _| None)).await;
    let client = client.with_timeout(Duration::from_millis(50));
    assert!(matches!(
        client.call("slow", Map::new()).await,
        Err(McpError::Timeout(_))
    ));
}
