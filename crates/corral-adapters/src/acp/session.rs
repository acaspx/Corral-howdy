//! An ACP session: the handshake, a prompt turn and its streamed updates, and cancel.

use super::AcpError;
use super::rpc::{Incoming, Reply, Rpc, RpcError};
use agent_client_protocol_schema::v1 as acp;
use corral_core::event::StepStatus;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

/// Something the agent streamed during a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpUpdate {
    /// More of the agent's answer. Untrusted text.
    Text(String),
    /// The agent's whole plan, in order: each step's title (untrusted) and status.
    Plan(Vec<(String, StepStatus)>),
    /// The agent started a tool call of its own. Untrusted title.
    ToolCall {
        /// The agent's ID for the call.
        id: String,
        /// What the agent says it's doing.
        title: String,
    },
    /// The agent asked to run a tool, and Corral refused: it can't decide such requests yet.
    PermissionRefused {
        /// What the agent said it wanted to do. Untrusted.
        title: String,
    },
    /// An update Corral couldn't read, skipped.
    Skipped {
        /// Its `sessionUpdate` kind, as the agent sent it.
        kind: String,
    },
}

/// Why a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The agent finished.
    EndTurn,
    /// It ran out of tokens.
    MaxTokens,
    /// It hit its limit on model requests.
    MaxTurnRequests,
    /// The model refused.
    Refusal,
    /// Corral cancelled it.
    Cancelled,
    /// A reason this version of the protocol crate doesn't know.
    Other,
}

impl From<acp::StopReason> for StopReason {
    fn from(reason: acp::StopReason) -> Self {
        // The schema's enum is non-exhaustive: a newer agent's reason reads as `Other`.
        #[allow(clippy::wildcard_enum_match_arm)]
        match reason {
            acp::StopReason::EndTurn => Self::EndTurn,
            acp::StopReason::MaxTokens => Self::MaxTokens,
            acp::StopReason::MaxTurnRequests => Self::MaxTurnRequests,
            acp::StopReason::Refusal => Self::Refusal,
            acp::StopReason::Cancelled => Self::Cancelled,
            _ => Self::Other,
        }
    }
}

/// An open session with an ACP agent.
pub struct AcpSession {
    rpc: Rpc,
    id: String,
}

impl AcpSession {
    /// Does the handshake over `read` and `write` (the agent's stdout and stdin) and opens a
    /// session in `cwd`. What the agent streams arrives on the returned receiver.
    pub async fn open<R, W>(
        read: R,
        write: W,
        cwd: PathBuf,
    ) -> Result<(Self, mpsc::UnboundedReceiver<AcpUpdate>), AcpError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let (updates, received) = mpsc::unbounded_channel();
        let rpc = Rpc::start(read, write, Arc::new(Client { updates }));
        // Nothing served yet: no file reads or writes, no terminal (TP-ACP-11).
        let initialize =
            acp::InitializeRequest::new(agent_client_protocol_schema::ProtocolVersion::V1)
                .client_capabilities(acp::ClientCapabilities::new())
                .client_info(acp::Implementation::new(
                    "Corral",
                    env!("CARGO_PKG_VERSION"),
                ));
        let _: acp::InitializeResponse = call(&rpc, "initialize", &initialize).await?;
        // No MCP servers: Corral's own MCP client is the only one (S3, R1).
        let new = acp::NewSessionRequest::new(cwd).mcp_servers(Vec::new());
        let opened: acp::NewSessionResponse = call(&rpc, "session/new", &new).await?;
        Ok((
            Self {
                rpc,
                id: opened.session_id.to_string(),
            },
            received,
        ))
    }

    /// The agent's ID for this session.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Sends `text` as a prompt and waits for the turn to end. Its updates stream meanwhile.
    pub async fn prompt(&self, text: &str) -> Result<StopReason, AcpError> {
        let prompt = acp::PromptRequest::new(
            self.id.clone(),
            vec![acp::ContentBlock::Text(acp::TextContent::new(text))],
        );
        let ended: acp::PromptResponse = call(&self.rpc, "session/prompt", &prompt).await?;
        Ok(ended.stop_reason.into())
    }

    /// Asks the agent to stop the turn. It answers the prompt with `cancelled`.
    pub async fn cancel(&self) -> Result<(), AcpError> {
        self.rpc
            .notify("session/cancel", json!({"sessionId": self.id}))
            .await
    }
}

async fn call<P, T>(rpc: &Rpc, method: &str, params: &P) -> Result<T, AcpError>
where
    P: serde::Serialize,
    T: serde::de::DeserializeOwned,
{
    let params = serde_json::to_value(params).map_err(|e| AcpError::Protocol(e.to_string()))?;
    let answer = rpc.request(method, params).await?;
    serde_json::from_value(answer).map_err(|e| AcpError::Protocol(format!("{method}: {e}")))
}

/// Corral, as the agent sees it.
struct Client {
    updates: mpsc::UnboundedSender<AcpUpdate>,
}

impl Client {
    fn send(&self, update: AcpUpdate) {
        // The session was dropped: nobody is listening any more, and the agent is being stopped.
        let _ = self.updates.send(update);
    }

    fn session_update(&self, params: Value) {
        let kind = params
            .pointer("/update/sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let Ok(note) = serde_json::from_value::<acp::SessionNotification>(params) else {
            self.send(AcpUpdate::Skipped { kind });
            return;
        };
        // The schema's enum is non-exhaustive; updates Corral doesn't show are dropped.
        #[allow(clippy::wildcard_enum_match_arm)]
        match note.update {
            acp::SessionUpdate::AgentMessageChunk(chunk) => {
                if let acp::ContentBlock::Text(text) = chunk.content {
                    self.send(AcpUpdate::Text(text.text));
                }
            }
            acp::SessionUpdate::Plan(plan) => {
                let steps = plan
                    .entries
                    .into_iter()
                    .map(|e| (e.content, status(&e.status)))
                    .collect();
                self.send(AcpUpdate::Plan(steps));
            }
            acp::SessionUpdate::ToolCall(call) => {
                self.send(AcpUpdate::ToolCall {
                    id: call.tool_call_id.to_string(),
                    title: call.title,
                });
            }
            _ => {}
        }
    }
}

fn status(status: &acp::PlanEntryStatus) -> StepStatus {
    // Non-exhaustive: an unknown status is shown as pending rather than done.
    #[allow(clippy::wildcard_enum_match_arm)]
    match status {
        acp::PlanEntryStatus::InProgress => StepStatus::InProgress,
        acp::PlanEntryStatus::Completed => StepStatus::Done,
        _ => StepStatus::Pending,
    }
}

impl Incoming for Client {
    fn notification(&self, method: &str, params: Value) {
        if method == "session/update" {
            self.session_update(params);
        }
    }

    fn request(self: Arc<Self>, method: String, params: Value) -> BoxFuture<'static, Reply> {
        Box::pin(async move {
            match method.as_str() {
                // Corral can't decide these yet, so the answer is never "allow" (TP-ACP-13).
                "session/request_permission" => {
                    let title = params
                        .pointer("/toolCall/title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    self.send(AcpUpdate::PermissionRefused { title });
                    Ok(json!({"outcome": {"outcome": "cancelled"}}))
                }
                // Not advertised, so not served (TP-ACP-11).
                _ => Err(RpcError::method_not_found(&method)),
            }
        })
    }
}
