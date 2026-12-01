//! The client side of an MCP session: the handshake, the tools a server offers, and calls.

use super::http::{Http, HttpChannel};
use super::rpc::{Channel, Rpc, one_line};
use super::{
    DEFAULT_TIMEOUT, MAX_DESCRIPTION, MAX_OUTPUT, MAX_PAGES, MAX_SCHEMA, MAX_TOOLS, McpError,
    PROTOCOL_VERSION, SUPPORTED_VERSIONS,
};
use corral_core::agent_text::AgentText;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};

/// The longest server name or title kept, in characters.
const MAX_LABEL: usize = 64;

/// Who the server says it is, cleaned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The MCP version it speaks, one of [`SUPPORTED_VERSIONS`].
    pub protocol: String,
}

/// A tool a server offers, as Corral will offer it.
#[derive(Debug, Clone, PartialEq)]
pub struct McpTool {
    /// `<server>/<tool>`: the name rules and checkpoints use.
    pub id: String,
    /// The tool's own name on the server.
    pub name: String,
    /// Its title, if it gave one, cleaned.
    pub title: Option<String>,
    /// What it says it does, cleaned and capped. Untrusted.
    pub description: String,
    /// The JSON schema for its arguments: an object, at most [`MAX_SCHEMA`] bytes.
    pub input_schema: Value,
    /// The server's `readOnlyHint`, kept only to show. It decides nothing (TP-MCP-07).
    pub read_only_hint: Option<bool>,
}

/// The tools a server offers, and what was left out and why.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolList {
    /// The tools Corral can offer.
    pub tools: Vec<McpTool>,
    /// What was left out, in plain words, names cleaned.
    pub skipped: Vec<String>,
}

/// What a call returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpOutput {
    /// Its text, cleaned and capped at [`MAX_OUTPUT`] characters. Untrusted.
    pub text: String,
    /// The tool says the call failed.
    pub is_error: bool,
    /// The text was cut to fit.
    pub truncated: bool,
}

/// A session with one MCP server.
pub struct McpClient {
    rpc: Box<dyn Channel>,
    server: String,
    timeout: Duration,
}

impl McpClient {
    /// Connects to the server named `server` over `read` and `write` (its stdout and stdin):
    /// `initialize`, offering no capabilities, then `notifications/initialized`. A version
    /// Corral doesn't speak is refused.
    pub async fn connect<R, W>(
        server: &str,
        read: R,
        write: W,
    ) -> Result<(Self, ServerInfo), McpError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        Self::handshake(server, Box::new(Rpc::start(read, write))).await
    }

    /// Connects to the server named `server` at `url` over streamable HTTP, sending `token` (if
    /// any) as a bearer token to that address only (TP-MCP-71). The handshake is the same.
    pub async fn connect_http(
        server: &str,
        http: Arc<dyn Http>,
        url: &str,
        token: Option<String>,
    ) -> Result<(Self, ServerInfo), McpError> {
        Self::handshake(server, Box::new(HttpChannel::new(http, url, token))).await
    }

    async fn handshake(
        server: &str,
        rpc: Box<dyn Channel>,
    ) -> Result<(Self, ServerInfo), McpError> {
        corral_policy::mcp_tool(server, "tool")
            .map_err(|_| McpError::BadName(one_line(server, MAX_LABEL)))?;
        let client = Self {
            rpc,
            server: server.to_owned(),
            timeout: DEFAULT_TIMEOUT,
        };
        let result = client
            .rpc
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "Corral", "version": env!("CARGO_PKG_VERSION")}
                }),
                client.timeout,
            )
            .await?;
        let protocol = result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !SUPPORTED_VERSIONS.contains(&protocol) {
            return Err(McpError::Protocol(format!(
                "it speaks MCP {}, which Corral doesn't",
                one_line(protocol, MAX_LABEL)
            )));
        }
        let info = &result["serverInfo"];
        let info = ServerInfo {
            name: one_line(info["name"].as_str().unwrap_or(""), MAX_LABEL),
            version: one_line(info["version"].as_str().unwrap_or(""), MAX_LABEL),
            protocol: protocol.to_owned(),
        };
        client
            .rpc
            .notify("notifications/initialized", json!({}))
            .await?;
        Ok((client, info))
    }

    /// The same session, waiting up to `timeout` for each answer.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The server's name in Corral.
    pub fn server(&self) -> &str {
        &self.server
    }

    /// The tools the server offers (`tools/list`, following pages), at most [`MAX_TOOLS`]. A
    /// tool without a name the policy can use, without an object schema, with a schema over
    /// [`MAX_SCHEMA`], or named twice is left out and listed in `skipped`.
    pub async fn tools(&self) -> Result<ToolList, McpError> {
        let mut list = ToolList::default();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let params = match &cursor {
                Some(cursor) => json!({"cursor": cursor}),
                None => json!({}),
            };
            let page = self.rpc.request("tools/list", params, self.timeout).await?;
            let Some(tools) = page.get("tools").and_then(Value::as_array) else {
                return Err(McpError::Protocol(
                    "tools/list without a list of tools".into(),
                ));
            };
            for (i, tool) in tools.iter().enumerate() {
                if list.tools.len() == MAX_TOOLS {
                    let left = tools.len() - i;
                    list.skipped.push(format!(
                        "more than {MAX_TOOLS} tools: {left} or more were left out"
                    ));
                    return Ok(list);
                }
                match self.tool(tool, &list.tools) {
                    Ok(tool) => list.tools.push(tool),
                    Err(why) => list.skipped.push(why),
                }
            }
            cursor = page
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if cursor.is_none() {
                return Ok(list);
            }
            if list.tools.len() == MAX_TOOLS {
                list.skipped.push(format!(
                    "more than {MAX_TOOLS} tools: the rest were left out"
                ));
                return Ok(list);
            }
        }
        list.skipped.push(format!(
            "more than {MAX_PAGES} pages of tools: the rest were left out"
        ));
        Ok(list)
    }

    /// One entry of `tools/list`, or why it's left out.
    fn tool(&self, raw: &Value, taken: &[McpTool]) -> Result<McpTool, String> {
        let name = raw.get("name").and_then(Value::as_str).unwrap_or("");
        let shown = one_line(name, MAX_LABEL);
        let Ok(id) = corral_policy::mcp_tool(&self.server, name) else {
            return Err(format!("{shown:?}: not a tool name Corral can use"));
        };
        if taken.iter().any(|tool| tool.id == id) {
            return Err(format!("{shown:?}: named twice"));
        }
        let schema = raw.get("inputSchema").cloned().unwrap_or(Value::Null);
        if !schema.is_object() {
            return Err(format!("{shown:?}: no schema for its arguments"));
        }
        let size = serde_json::to_vec(&schema).map_or(usize::MAX, |bytes| bytes.len());
        if size > MAX_SCHEMA {
            return Err(format!("{shown:?}: its schema is over {MAX_SCHEMA} bytes"));
        }
        Ok(McpTool {
            id,
            name: name.to_owned(),
            title: raw
                .get("title")
                .and_then(Value::as_str)
                .map(|title| one_line(title, MAX_LABEL))
                .filter(|title| !title.is_empty()),
            description: AgentText::new(
                raw.get("description").and_then(Value::as_str).unwrap_or(""),
                MAX_DESCRIPTION,
            )
            .as_str()
            .to_owned(),
            input_schema: schema,
            read_only_hint: raw
                .get("annotations")
                .and_then(|a| a.get("readOnlyHint"))
                .and_then(Value::as_bool),
        })
    }

    /// Calls the server's tool `tool` (its own name, not `<server>/<tool>`) with `arguments`
    /// (`tools/call`). Only call it with an `AllowToken` for `mcp.call` on that tool: the gateway
    /// does. A tool's own error (`isError`) is output; an error from the server is an error.
    pub async fn call(
        &self,
        tool: &str,
        arguments: Map<String, Value>,
    ) -> Result<McpOutput, McpError> {
        corral_policy::mcp_tool(&self.server, tool)
            .map_err(|_| McpError::BadName(one_line(tool, MAX_LABEL)))?;
        let result = self
            .rpc
            .request(
                "tools/call",
                json!({"name": tool, "arguments": arguments}),
                self.timeout,
            )
            .await?;
        let mut pieces: Vec<String> = Vec::new();
        for block in result
            .get("content")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            pieces.push(match block.get("type").and_then(Value::as_str) {
                Some("text") => block["text"].as_str().unwrap_or("").to_owned(),
                Some("resource") => match block["resource"]["text"].as_str() {
                    Some(text) => text.to_owned(),
                    None => "[a resource Corral doesn't pass on]".to_owned(),
                },
                Some("image") => "[an image Corral doesn't pass on]".to_owned(),
                Some("audio") => "[audio Corral doesn't pass on]".to_owned(),
                Some(_) | None => "[content Corral doesn't pass on]".to_owned(),
            });
        }
        if pieces.iter().all(String::is_empty)
            && let Some(structured) = result.get("structuredContent")
        {
            pieces = vec![structured.to_string()];
        }
        let text = AgentText::new(&pieces.join("\n"), MAX_OUTPUT);
        Ok(McpOutput {
            text: text.as_str().to_owned(),
            is_error: result
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            truncated: text.is_truncated(),
        })
    }
}
