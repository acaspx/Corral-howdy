//! Newline-delimited JSON-RPC 2.0 over an MCP server's stdio, as a client. Lines are bounded
//! ([`MAX_LINE`]); anything that isn't a JSON-RPC message ends the connection, and everyone
//! waiting learns why. A request from the server gets "method not found", except `ping`, since
//! Corral offers the server no capabilities.

use super::{MAX_LINE, McpError};
use crate::BoxFuture;
use corral_core::agent_text::AgentText;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

type Writer = Box<dyn AsyncWrite + Send + Unpin>;
type Waiting = oneshot::Sender<Result<Value, McpError>>;

#[derive(Default)]
struct Pending {
    waiting: HashMap<u64, Waiting>,
    /// Why the connection ended, once it has.
    ended: Option<McpError>,
}

/// How the client sends a server messages: newline-delimited over stdio ([`Rpc`]), or a POST
/// each over streamable HTTP (`super::http::HttpChannel`).
pub(super) trait Channel: Send + Sync {
    /// Sends a request and waits up to `timeout` for its answer.
    fn request<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Value, McpError>>;
    /// Sends a notification.
    fn notify<'a>(&'a self, method: &'a str, params: Value) -> BoxFuture<'a, Result<(), McpError>>;
}

impl Channel for Rpc {
    fn request<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Value, McpError>> {
        Box::pin(Rpc::request(self, method, params, timeout))
    }

    fn notify<'a>(&'a self, method: &'a str, params: Value) -> BoxFuture<'a, Result<(), McpError>> {
        Box::pin(Rpc::notify(self, method, params))
    }
}

/// One JSON-RPC connection to a server.
pub(super) struct Rpc {
    out: Arc<tokio::sync::Mutex<Writer>>,
    pending: Arc<Mutex<Pending>>,
    next_id: AtomicU64,
    reader: JoinHandle<()>,
}

impl Rpc {
    /// Starts reading `read` on its own task.
    pub(super) fn start<R, W>(read: R, write: W) -> Self
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let out: Arc<tokio::sync::Mutex<Writer>> =
            Arc::new(tokio::sync::Mutex::new(Box::new(write)));
        let pending = Arc::new(Mutex::new(Pending::default()));
        let reader = tokio::spawn(read_loop(
            BufReader::new(read),
            out.clone(),
            pending.clone(),
        ));
        Self {
            out,
            pending,
            next_id: AtomicU64::new(1),
            reader,
        }
    }

    /// Sends a request and waits up to `timeout` for its answer. On a timeout the server is told
    /// the request is cancelled, and a late answer is dropped.
    pub(super) async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, McpError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().map_err(|_| McpError::Poisoned)?;
            if let Some(ended) = &pending.ended {
                return Err(ended.clone());
            }
            pending.waiting.insert(id, tx);
        }
        write_line(
            &self.out,
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )
        .await?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(answer) => answer.map_err(|_| McpError::Closed)?,
            Err(_) => {
                if let Ok(mut pending) = self.pending.lock() {
                    pending.waiting.remove(&id);
                }
                let cancel = json!({"requestId": id, "reason": "Corral stopped waiting"});
                if let Err(e) = self.notify("notifications/cancelled", cancel).await {
                    // The timeout is the answer either way; the server may be gone.
                    eprintln!("corral: couldn't tell an MCP server a request was cancelled: {e}");
                }
                Err(McpError::Timeout(method.to_owned()))
            }
        }
    }

    /// Sends a notification.
    pub(super) async fn notify(&self, method: &str, params: Value) -> Result<(), McpError> {
        if let Some(ended) = self
            .pending
            .lock()
            .map_err(|_| McpError::Poisoned)?
            .ended
            .clone()
        {
            return Err(ended);
        }
        write_line(
            &self.out,
            &json!({"jsonrpc": "2.0", "method": method, "params": params}),
        )
        .await
    }
}

impl Drop for Rpc {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

async fn write_line(out: &tokio::sync::Mutex<Writer>, message: &Value) -> Result<(), McpError> {
    let mut line = serde_json::to_vec(message).map_err(|e| McpError::Protocol(e.to_string()))?;
    line.push(b'\n');
    let mut out = out.lock().await;
    out.write_all(&line)
        .await
        .map_err(|e| McpError::Io(e.to_string()))?;
    out.flush().await.map_err(|e| McpError::Io(e.to_string()))
}

async fn read_loop<R>(
    mut read: BufReader<R>,
    out: Arc<tokio::sync::Mutex<Writer>>,
    pending: Arc<Mutex<Pending>>,
) where
    R: AsyncRead + Send + Unpin,
{
    let ended = loop {
        let mut line = Vec::new();
        let limit = u64::try_from(MAX_LINE)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        match (&mut read).take(limit).read_until(b'\n', &mut line).await {
            Ok(0) => break McpError::Closed,
            Ok(_) => {}
            Err(e) => break McpError::Io(e.to_string()),
        }
        if line.last() != Some(&b'\n') && line.len() > MAX_LINE {
            break McpError::Protocol(format!("a line longer than {MAX_LINE} bytes"));
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if let Err(e) = dispatch(&line, &out, &pending) {
            break e;
        }
    };
    // Everyone still waiting learns why; later requests get the same answer.
    if let Ok(mut pending) = pending.lock() {
        for (_, waiting) in pending.waiting.drain() {
            // The requester may have given up already; nothing else to tell.
            let _ = waiting.send(Err(ended.clone()));
        }
        pending.ended = Some(ended);
    }
}

fn dispatch(
    line: &[u8],
    out: &Arc<tokio::sync::Mutex<Writer>>,
    pending: &Arc<Mutex<Pending>>,
) -> Result<(), McpError> {
    let message: Value =
        serde_json::from_slice(line).map_err(|e| McpError::Protocol(format!("not JSON: {e}")))?;
    let Some(fields) = message.as_object() else {
        return Err(McpError::Protocol("not a JSON-RPC message".into()));
    };
    let method = fields.get("method").and_then(Value::as_str);
    match (method, fields.get("id")) {
        (Some(method), Some(id)) => {
            // Corral offered the server nothing to ask for; only a ping is answered.
            let reply = if method == "ping" {
                json!({"jsonrpc": "2.0", "id": id, "result": {}})
            } else {
                json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": "Corral doesn't serve this"}})
            };
            let out = out.clone();
            tokio::spawn(async move {
                if let Err(e) = write_line(&out, &reply).await {
                    // The server hung up before its answer: the read loop reports the close.
                    eprintln!("corral: couldn't answer an MCP server's request: {e}");
                }
            });
            Ok(())
        }
        // Notifications (logging, list changes, progress) change nothing here.
        (Some(_), None) => Ok(()),
        (None, Some(id)) => {
            let Some(id) = id.as_u64() else {
                // Not one of Corral's ids: nobody is waiting for it.
                return Ok(());
            };
            let answer = match (fields.get("result"), fields.get("error")) {
                (_, Some(error)) => Err(McpError::Server {
                    code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: one_line(
                        error.get("message").and_then(Value::as_str).unwrap_or(""),
                        280,
                    ),
                }),
                (Some(result), None) => Ok(result.clone()),
                (None, None) => Err(McpError::Protocol(
                    "a response with no result or error".into(),
                )),
            };
            let waiting = pending
                .lock()
                .map_err(|_| McpError::Poisoned)?
                .waiting
                .remove(&id);
            if let Some(waiting) = waiting {
                // The requester may have given up already.
                let _ = waiting.send(answer);
            }
            Ok(())
        }
        (None, None) => Err(McpError::Protocol(
            "a message with neither a method nor an id".into(),
        )),
    }
}

/// The answer in a response message: its result, or the server's error, cleaned.
pub(super) fn answer_of(fields: &serde_json::Map<String, Value>) -> Result<Value, McpError> {
    match (fields.get("result"), fields.get("error")) {
        (_, Some(error)) => Err(McpError::Server {
            code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
            message: one_line(
                error.get("message").and_then(Value::as_str).unwrap_or(""),
                280,
            ),
        }),
        (Some(result), None) => Ok(result.clone()),
        (None, None) => Err(McpError::Protocol(
            "a response with no result or error".into(),
        )),
    }
}

/// Untrusted text from a server as one clean line of at most `max` characters.
pub(super) fn one_line(raw: &str, max: usize) -> String {
    AgentText::new(raw, max).as_str().replace('\n', " ")
}
