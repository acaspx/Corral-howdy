//! Newline-delimited JSON-RPC 2.0, as the Agent Client Protocol speaks it over a CLI agent's
//! stdio. Everything the agent sends is untrusted: lines are bounded ([`MAX_LINE`]), anything
//! that isn't a JSON-RPC message ends the connection, and a request from the agent is answered by
//! the [`Incoming`] handler on its own task, so a slow answer (a checkpoint waiting on the user)
//! never stops the session reading.

use super::AcpError;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// The longest line Corral reads from an agent, in bytes. A longer one ends the session rather
/// than filling memory.
pub const MAX_LINE: usize = 4 * 1024 * 1024;

/// A JSON-RPC error, sent to the agent or received from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcError {
    /// The JSON-RPC error code.
    pub code: i64,
    /// What went wrong.
    pub message: String,
}

impl RpcError {
    /// `-32601`: Corral doesn't serve this method.
    pub fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("Corral doesn't serve {method}"),
        }
    }

    /// `-32602`: the parameters couldn't be read.
    pub fn invalid_params(why: &str) -> Self {
        Self {
            code: -32602,
            message: format!("invalid params: {why}"),
        }
    }
}

/// What a request from the agent gets back.
pub type Reply = Result<Value, RpcError>;

/// Handles what the agent sends Corral.
pub trait Incoming: Send + Sync + 'static {
    /// A notification: no answer.
    fn notification(&self, method: &str, params: Value);
    /// A request: its answer.
    fn request(self: Arc<Self>, method: String, params: Value) -> BoxFuture<'static, Reply>;
}

type Writer = Box<dyn AsyncWrite + Send + Unpin>;
type Waiting = oneshot::Sender<Result<Value, AcpError>>;

#[derive(Default)]
struct Pending {
    waiting: HashMap<u64, Waiting>,
    /// Why the connection ended, once it has.
    ended: Option<AcpError>,
}

/// One JSON-RPC connection to an agent.
pub struct Rpc {
    out: Arc<tokio::sync::Mutex<Writer>>,
    pending: Arc<Mutex<Pending>>,
    next_id: AtomicU64,
    reader: JoinHandle<()>,
}

impl Rpc {
    /// Starts reading `read` on its own task; `incoming` handles what the agent sends.
    pub fn start<R, W>(read: R, write: W, incoming: Arc<dyn Incoming>) -> Self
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
            incoming,
        ));
        Self {
            out,
            pending,
            next_id: AtomicU64::new(1),
            reader,
        }
    }

    /// Sends a request and waits for its answer.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, AcpError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().map_err(|_| AcpError::Poisoned)?;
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
        rx.await.map_err(|_| AcpError::Closed)?
    }

    /// Sends a notification.
    pub async fn notify(&self, method: &str, params: Value) -> Result<(), AcpError> {
        if let Some(ended) = self
            .pending
            .lock()
            .map_err(|_| AcpError::Poisoned)?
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

async fn write_line(out: &tokio::sync::Mutex<Writer>, message: &Value) -> Result<(), AcpError> {
    let mut line = serde_json::to_vec(message).map_err(|e| AcpError::Protocol(e.to_string()))?;
    line.push(b'\n');
    let mut out = out.lock().await;
    out.write_all(&line)
        .await
        .map_err(|e| AcpError::Io(e.to_string()))?;
    out.flush().await.map_err(|e| AcpError::Io(e.to_string()))
}

async fn read_loop<R>(
    mut read: BufReader<R>,
    out: Arc<tokio::sync::Mutex<Writer>>,
    pending: Arc<Mutex<Pending>>,
    incoming: Arc<dyn Incoming>,
) where
    R: AsyncRead + Send + Unpin,
{
    let ended = loop {
        let mut line = Vec::new();
        let limit = u64::try_from(MAX_LINE)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        match (&mut read).take(limit).read_until(b'\n', &mut line).await {
            Ok(0) => break AcpError::Closed,
            Ok(_) => {}
            Err(e) => break AcpError::Io(e.to_string()),
        }
        if line.last() != Some(&b'\n') && line.len() > MAX_LINE {
            break AcpError::Protocol(format!("a line longer than {MAX_LINE} bytes"));
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if let Err(e) = dispatch(&line, &out, &pending, &incoming) {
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
    incoming: &Arc<dyn Incoming>,
) -> Result<(), AcpError> {
    let message: Value =
        serde_json::from_slice(line).map_err(|e| AcpError::Protocol(format!("not JSON: {e}")))?;
    let Some(fields) = message.as_object() else {
        return Err(AcpError::Protocol("not a JSON-RPC message".into()));
    };
    let method = fields.get("method").and_then(Value::as_str);
    let params = fields.get("params").cloned().unwrap_or(Value::Null);
    match (method, fields.get("id")) {
        (Some(method), Some(id)) => {
            let (id, method, incoming, out) =
                (id.clone(), method.to_owned(), incoming.clone(), out.clone());
            tokio::spawn(async move {
                let reply = match incoming.request(method, params).await {
                    Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                    Err(e) => json!({"jsonrpc": "2.0", "id": id,
                        "error": {"code": e.code, "message": e.message}}),
                };
                if let Err(e) = write_line(&out, &reply).await {
                    // The agent hung up before its answer: the read loop reports the close.
                    eprintln!("corral: couldn't answer an ACP agent's request: {e}");
                }
            });
            Ok(())
        }
        (Some(method), None) => {
            incoming.notification(method, params);
            Ok(())
        }
        (None, Some(id)) => {
            let Some(id) = id.as_u64() else {
                // Not one of Corral's ids: nobody is waiting for it.
                return Ok(());
            };
            let answer = match (fields.get("result"), fields.get("error")) {
                (_, Some(error)) => Err(AcpError::Agent {
                    code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                }),
                (Some(result), None) => Ok(result.clone()),
                (None, None) => Err(AcpError::Protocol(
                    "a response with no result or error".into(),
                )),
            };
            let waiting = pending
                .lock()
                .map_err(|_| AcpError::Poisoned)?
                .waiting
                .remove(&id);
            if let Some(waiting) = waiting {
                // The requester may have given up already.
                let _ = waiting.send(answer);
            }
            Ok(())
        }
        (None, None) => Err(AcpError::Protocol(
            "a message with neither a method nor an id".into(),
        )),
    }
}
