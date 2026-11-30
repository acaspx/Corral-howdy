//! An ACP session: the handshake, a prompt turn and its streamed updates, and cancel.

use super::AcpError;
use super::host::{AcpHost, PermissionAsk, Permit, Refusing, TerminalCall};
use super::rpc::{Incoming, Reply, Rpc, RpcError};
use corral_core::event::StepStatus;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

/// Something the agent streamed during a turn.
#[derive(Debug, Clone, PartialEq)]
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
    /// The agent switched the session's permission mode. Untrusted ID.
    ModeChanged {
        /// The mode it says it's in now.
        mode: String,
    },
    /// The session's running cost so far, as the agent reports it (`usage_update`). Untrusted.
    Cost {
        /// The amount, in `currency`.
        amount: f64,
        /// Its currency code, e.g. `USD`.
        currency: String,
    },
    /// An update Corral couldn't read, skipped.
    Skipped {
        /// Its `sessionUpdate` kind, as the agent sent it.
        kind: String,
    },
}

/// The tokens one turn used, as the agent reported them. Untrusted numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnUsage {
    /// Input tokens, cache reads and writes included.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
}

impl TurnUsage {
    fn read(usage: Option<&Value>) -> Option<Self> {
        let usage = usage?.as_object()?;
        let count = |name: &str| usage.get(name).and_then(Value::as_u64).unwrap_or(0);
        Some(Self {
            input_tokens: count("inputTokens")
                .saturating_add(count("cachedReadTokens"))
                .saturating_add(count("cachedWriteTokens")),
            output_tokens: count("outputTokens"),
        })
    }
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

impl StopReason {
    /// Reads the agent's `stopReason`. One this version of Corral doesn't know is `Other`.
    fn parse(reason: &str) -> Self {
        match reason {
            "end_turn" => Self::EndTurn,
            "max_tokens" => Self::MaxTokens,
            "max_turn_requests" => Self::MaxTurnRequests,
            "refusal" => Self::Refusal,
            "cancelled" => Self::Cancelled,
            _ => Self::Other,
        }
    }
}

/// The protocol version Corral speaks.
const PROTOCOL_VERSION: u64 = 1;

/// An open session with an ACP agent.
pub struct AcpSession {
    rpc: Rpc,
    id: String,
    mode: Option<String>,
}

impl AcpSession {
    /// Does the handshake over `read` and `write` (the agent's stdout and stdin) and opens a
    /// session in `cwd`, serving nothing and permitting nothing. What the agent streams arrives
    /// on the returned receiver.
    pub async fn open<R, W>(
        read: R,
        write: W,
        cwd: PathBuf,
    ) -> Result<(Self, mpsc::UnboundedReceiver<AcpUpdate>), AcpError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        Self::open_with(read, write, cwd, Arc::new(Refusing)).await
    }

    /// The same, with `host` deciding what Corral serves the agent.
    pub async fn open_with<R, W>(
        read: R,
        write: W,
        cwd: PathBuf,
        host: Arc<dyn AcpHost>,
    ) -> Result<(Self, mpsc::UnboundedReceiver<AcpUpdate>), AcpError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        Self::open_with_meta(read, write, cwd, host, None).await
    }

    /// The same, opening the session with `meta` as its `_meta`: options an agent takes from its
    /// host (Claude Code's adapter: no bypass mode).
    pub async fn open_with_meta<R, W>(
        read: R,
        write: W,
        cwd: PathBuf,
        host: Arc<dyn AcpHost>,
        meta: Option<Value>,
    ) -> Result<(Self, mpsc::UnboundedReceiver<AcpUpdate>), AcpError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let (updates, received) = mpsc::unbounded_channel();
        let (files, terminal) = (host.serves_files(), host.serves_terminal());
        let rpc = Rpc::start(read, write, Arc::new(Client { updates, host }));
        // Files and the terminal only when the host serves them through the gate (TP-ACP-08, 11).
        let initialized = rpc
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "clientCapabilities": {"fs": {"readTextFile": files, "writeTextFile": files}, "terminal": terminal},
                    "clientInfo": {"name": "Corral", "version": env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        if initialized.get("protocolVersion").and_then(Value::as_u64) != Some(PROTOCOL_VERSION) {
            return Err(AcpError::Protocol(format!(
                "the agent speaks protocol version {}, and Corral speaks {PROTOCOL_VERSION}",
                initialized.get("protocolVersion").unwrap_or(&Value::Null)
            )));
        }
        // No MCP servers: Corral's own MCP client is the only one (S3, R1).
        let mut new = json!({"cwd": cwd, "mcpServers": []});
        if let Some(meta) = meta {
            new["_meta"] = meta;
        }
        let opened = rpc.request("session/new", new).await?;
        let Some(id) = opened.get("sessionId").and_then(Value::as_str) else {
            return Err(AcpError::Protocol("session/new: no sessionId".into()));
        };
        let mode = opened
            .pointer("/modes/currentModeId")
            .and_then(Value::as_str)
            .map(str::to_owned);
        Ok((
            Self {
                id: id.to_owned(),
                rpc,
                mode,
            },
            received,
        ))
    }

    /// The permission mode the agent said the session opened in, if it has modes. Untrusted.
    pub fn mode(&self) -> Option<&str> {
        self.mode.as_deref()
    }

    /// Asks the agent to switch the session to permission mode `mode`.
    pub async fn set_mode(&mut self, mode: &str) -> Result<(), AcpError> {
        self.rpc
            .request(
                "session/set_mode",
                json!({"sessionId": self.id, "modeId": mode}),
            )
            .await?;
        self.mode = Some(mode.to_owned());
        Ok(())
    }

    /// The agent's ID for this session.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Sends `text` as a prompt and waits for the turn to end. Its updates stream meanwhile.
    pub async fn prompt(&self, text: &str) -> Result<StopReason, AcpError> {
        self.prompt_turn(text).await.map(|(reason, _)| reason)
    }

    /// The same, with the tokens the turn used, when the agent reports them (the prompt
    /// response's `usage`).
    pub async fn prompt_turn(
        &self,
        text: &str,
    ) -> Result<(StopReason, Option<TurnUsage>), AcpError> {
        let ended = self
            .rpc
            .request(
                "session/prompt",
                json!({"sessionId": self.id, "prompt": [{"type": "text", "text": text}]}),
            )
            .await?;
        let Some(reason) = ended.get("stopReason").and_then(Value::as_str) else {
            return Err(AcpError::Protocol("session/prompt: no stopReason".into()));
        };
        Ok((
            StopReason::parse(reason),
            TurnUsage::read(ended.get("usage")),
        ))
    }

    /// Asks the agent to stop the turn. It answers the prompt with `cancelled`.
    pub async fn cancel(&self) -> Result<(), AcpError> {
        self.rpc
            .notify("session/cancel", json!({"sessionId": self.id}))
            .await
    }
}

/// Corral, as the agent sees it.
struct Client {
    updates: mpsc::UnboundedSender<AcpUpdate>,
    host: Arc<dyn AcpHost>,
}

impl Client {
    fn send(&self, update: AcpUpdate) {
        // The session was dropped: nobody is listening any more, and the agent is being stopped.
        let _ = self.updates.send(update);
    }

    fn session_update(&self, params: &Value) {
        let Some(update) = params.get("update") else {
            self.send(AcpUpdate::Skipped {
                kind: String::new(),
            });
            return;
        };
        let kind = update
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or("");
        match read_update(kind, update) {
            Read::Update(update) => self.send(update),
            Read::NotShown => {}
            Read::Unreadable => self.send(AcpUpdate::Skipped {
                kind: kind.to_owned(),
            }),
        }
    }
}

enum Read {
    Update(AcpUpdate),
    /// A kind Corral knows and doesn't show (the agent's thoughts, its commands, its mode…).
    NotShown,
    /// A kind Corral doesn't know, or one it couldn't read.
    Unreadable,
}

fn read_update(kind: &str, update: &Value) -> Read {
    let text = |at: &str| {
        update
            .pointer(at)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    match kind {
        "agent_message_chunk" => match (text("/content/type").as_deref(), text("/content/text")) {
            (Some("text"), Some(said)) => Read::Update(AcpUpdate::Text(said)),
            // Images, audio and resources aren't shown as text.
            (Some(_), _) => Read::NotShown,
            (None, _) => Read::Unreadable,
        },
        "plan" => {
            let Some(entries) = update.get("entries").and_then(Value::as_array) else {
                return Read::Unreadable;
            };
            let steps = entries
                .iter()
                .filter_map(|entry| {
                    let title = entry.get("content")?.as_str()?.to_owned();
                    let status = match entry.get("status").and_then(Value::as_str) {
                        Some("in_progress") => StepStatus::InProgress,
                        Some("completed") => StepStatus::Done,
                        // Pending, or a status this version doesn't know: not shown as done.
                        _ => StepStatus::Pending,
                    };
                    Some((title, status))
                })
                .collect();
            Read::Update(AcpUpdate::Plan(steps))
        }
        "usage_update" => match (
            update.pointer("/cost/amount").and_then(Value::as_f64),
            text("/cost/currency"),
        ) {
            (Some(amount), Some(currency)) => Read::Update(AcpUpdate::Cost { amount, currency }),
            // How full the context is, without a cost: not shown.
            _ => Read::NotShown,
        },
        "current_mode_update" => match text("/currentModeId") {
            Some(mode) => Read::Update(AcpUpdate::ModeChanged { mode }),
            None => Read::Unreadable,
        },
        "tool_call" => match (text("/toolCallId"), text("/title")) {
            (Some(id), Some(title)) => Read::Update(AcpUpdate::ToolCall { id, title }),
            _ => Read::Unreadable,
        },
        "user_message_chunk"
        | "agent_thought_chunk"
        | "tool_call_update"
        | "plan_update"
        | "plan_removed"
        | "available_commands_update"
        | "config_option_update"
        | "session_info_update"
        | "notice" => Read::NotShown,
        _ => Read::Unreadable,
    }
}

impl Incoming for Client {
    fn notification(&self, method: &str, params: Value) {
        if method == "session/update" {
            self.session_update(&params);
        }
    }

    fn request(self: Arc<Self>, method: String, params: Value) -> BoxFuture<'static, Reply> {
        Box::pin(async move {
            match method.as_str() {
                "session/request_permission" => Ok(self.permission(&params).await),
                "fs/read_text_file" if self.host.serves_files() => {
                    let path = string(&params, "path")?;
                    let text = self.host.read(path).await?;
                    let line = params.get("line").and_then(Value::as_u64);
                    let limit = params.get("limit").and_then(Value::as_u64);
                    Ok(json!({"content": lines(&text, line, limit)}))
                }
                "fs/write_text_file" if self.host.serves_files() => {
                    let path = string(&params, "path")?;
                    let content = string(&params, "content")?;
                    self.host.write(path, content).await?;
                    Ok(json!({}))
                }
                other => match TerminalCall::of(other) {
                    Some(call) if self.host.serves_terminal() => {
                        self.host.terminal(call, params).await
                    }
                    // Not advertised, so not served (TP-ACP-11).
                    Some(_) | None => Err(RpcError::method_not_found(&method)),
                },
            }
        })
    }
}

impl Client {
    /// Decides a permission request through the host, and answers with a one-time option only:
    /// "allow for the rest of the run" is Corral's own grant, never the agent's (TP-ACP-09).
    async fn permission(&self, params: &Value) -> Value {
        let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let field = |name: &str| {
            call.get(name)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let ask = PermissionAsk {
            kind: field("kind"),
            title: field("title"),
            locations: call
                .get("locations")
                .and_then(Value::as_array)
                .map(|all| {
                    all.iter()
                        .filter_map(|l| l.get("path")?.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            input: call.get("rawInput").cloned().unwrap_or(Value::Null),
        };
        let title = ask.title.clone();
        let option = |kind: &str| {
            params
                .get("options")
                .and_then(Value::as_array)?
                .iter()
                .find(|o| o.get("kind").and_then(Value::as_str) == Some(kind))?
                .get("optionId")
                .cloned()
        };
        let picked = match self.host.permit(ask).await {
            // An agent that offers no one-time allow gets a refusal.
            Permit::Once => option("allow_once")
                .map(|id| (id, true))
                .or_else(|| option("reject_once").map(|id| (id, false))),
            Permit::Reject => option("reject_once").map(|id| (id, false)),
            Permit::Cancel => None,
        };
        match picked {
            Some((id, true)) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
            Some((id, false)) => {
                self.send(AcpUpdate::PermissionRefused { title });
                json!({"outcome": {"outcome": "selected", "optionId": id}})
            }
            None => {
                self.send(AcpUpdate::PermissionRefused { title });
                json!({"outcome": {"outcome": "cancelled"}})
            }
        }
    }
}

fn string(params: &Value, name: &str) -> Result<String, RpcError> {
    params
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| RpcError::invalid_params(&format!("no {name}")))
}

/// Lines `line` (from 1) onward, at most `limit` of them, as ACP's read asks; the whole text
/// when neither is given.
fn lines(text: &str, line: Option<u64>, limit: Option<u64>) -> String {
    if line.is_none() && limit.is_none() {
        return text.to_owned();
    }
    let skip = usize::try_from(line.unwrap_or(1).saturating_sub(1)).unwrap_or(usize::MAX);
    let take = limit.map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(usize::MAX));
    text.split_inclusive('\n').skip(skip).take(take).collect()
}
