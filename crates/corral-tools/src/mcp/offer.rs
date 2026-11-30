//! A server's tools in the gateway (TP-MCP-20..26): each one a [`Tool`] of class `mcp.call`,
//! registered as `mcp:<server>/<tool>` (offered as `mcp_<server>_<tool>`), whose destination is
//! its `<server>/<tool>` name, so the policy decides it by its own rule. An untrusted server's
//! output taints the run, and so does offering its tools at all.

use super::{McpClient, ToolList};
use crate::{BoxFuture, Tool, ToolError, ToolGateway, ToolSpec};
use corral_core::domain::ActionClass;
use corral_policy::Policy;
use serde_json::Value;
use std::sync::Arc;

/// One MCP tool as the gateway runs it.
pub struct McpCallTool {
    /// `mcp:<server>/<tool>`.
    name: String,
    /// `<server>/<tool>`.
    id: String,
    /// The tool's own name on the server.
    tool: String,
    server: String,
    spec: ToolSpec,
    client: Arc<McpClient>,
    /// Whether the server's output and descriptions taint a run (the policy's `mcp_taints`).
    taints: bool,
}

/// Registers every tool in `list` from `client`'s server on `gateway`, deciding by `policy`
/// whether the server is trusted. Returns what couldn't be registered (a wire name over 64
/// characters, or one another tool already goes out under), in plain words.
pub fn offer(
    gateway: &mut ToolGateway,
    client: Arc<McpClient>,
    list: &ToolList,
    policy: &Policy,
) -> Vec<String> {
    let server = client.server().to_owned();
    let taints = policy.mcp_taints(&server);
    let mut skipped = Vec::new();
    for tool in &list.tools {
        let about = if tool.description.is_empty() {
            tool.title.clone().unwrap_or_else(|| tool.name.clone())
        } else {
            tool.description.clone()
        };
        let call = McpCallTool {
            name: format!("mcp:{}", tool.id),
            id: tool.id.clone(),
            tool: tool.name.clone(),
            server: server.clone(),
            spec: ToolSpec {
                description: format!("{about} (A tool from the MCP server \"{server}\".)"),
                parameters: tool.input_schema.clone(),
            },
            client: Arc::clone(&client),
            taints,
        };
        if let Err(e) = gateway.register(Arc::new(call)) {
            skipped.push(format!("{}: {e}", tool.id));
        }
    }
    skipped
}

impl McpCallTool {
    fn source(&self) -> Option<String> {
        self.taints.then(|| format!("MCP server {}", self.server))
    }
}

impl Tool for McpCallTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn class(&self) -> ActionClass {
        ActionClass::McpCall
    }

    fn untrusted_source(&self, _args: &Value) -> Option<String> {
        self.source()
    }

    fn untrusted_offer(&self) -> Option<String> {
        self.source().map(|source| format!("the tools of {source}"))
    }

    /// The tool's own name, whatever the arguments: the policy decides by it (TP-MCP-02).
    fn destination(&self, _args: &Value) -> Option<String> {
        Some(self.id.clone())
    }

    fn spec(&self) -> Option<ToolSpec> {
        Some(self.spec.clone())
    }

    fn call<'a>(&'a self, args: &'a Value) -> BoxFuture<'a, Result<String, ToolError>> {
        Box::pin(async move {
            let Some(arguments) = args.as_object() else {
                return Err(ToolError::BadArgs(
                    "an MCP tool takes an object of arguments".into(),
                ));
            };
            let out = self
                .client
                .call(&self.tool, arguments.clone())
                .await
                .map_err(|e| ToolError::Failed(e.to_string()))?;
            if out.is_error {
                return Err(ToolError::Failed(out.text));
            }
            Ok(if out.truncated {
                format!("{}\n[The server's output was cut to fit.]", out.text)
            } else {
                out.text
            })
        })
    }
}
