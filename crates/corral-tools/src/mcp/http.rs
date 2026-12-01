//! Streamable HTTP (MCP 2025-06-18; TP-MCP-71..75): each JSON-RPC message is a POST to the
//! server's one address, answered with JSON or a short event stream, or 202 for a notification.
//! The session ID the server gives at `initialize` goes with every later message, and so does
//! the protocol version agreed then. The token goes to that address only, as a bearer token:
//! redirects aren't followed. Everything the server sends is untrusted: answers are bounded
//! ([`MAX_LINE`]), and nothing it says, nor the token, is ever put in an error.

use super::rpc::{Channel, answer_of};
use super::{MAX_LINE, McpError};
use crate::BoxFuture;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What a POST got back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpReply {
    /// The HTTP status.
    pub status: u16,
    /// The `Content-Type`, as sent.
    pub content_type: String,
    /// The `Mcp-Session-Id` header, if there was one.
    pub session: Option<String>,
    /// The body, at most [`MAX_LINE`] bytes and one more (so a longer one is seen as such).
    pub body: Vec<u8>,
}

/// Sends a POST: HTTPS in the app, a fake in tests.
pub trait Http: Send + Sync + 'static {
    /// POSTs `body` to `url` with `headers`, or says why it couldn't (never with the headers).
    fn post(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> BoxFuture<'static, Result<HttpReply, String>>;
}

/// The longest session ID kept.
const MAX_SESSION: usize = 256;

/// A session with one server over streamable HTTP.
pub(super) struct HttpChannel {
    http: Arc<dyn Http>,
    url: String,
    /// Never printed: `HttpChannel` has no `Debug`.
    token: Option<String>,
    session: Mutex<Option<String>>,
    protocol: Mutex<Option<String>>,
    next_id: AtomicU64,
}

impl HttpChannel {
    pub(super) fn new(http: Arc<dyn Http>, url: &str, token: Option<String>) -> Self {
        Self {
            http,
            url: url.to_owned(),
            token,
            session: Mutex::new(None),
            protocol: Mutex::new(None),
            next_id: AtomicU64::new(1),
        }
    }

    fn headers(&self) -> Result<Vec<(String, String)>, McpError> {
        let mut headers = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            (
                "Accept".to_owned(),
                "application/json, text/event-stream".to_owned(),
            ),
        ];
        if let Some(token) = &self.token {
            headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
        }
        if let Some(protocol) = self
            .protocol
            .lock()
            .map_err(|_| McpError::Poisoned)?
            .clone()
        {
            headers.push(("MCP-Protocol-Version".to_owned(), protocol));
        }
        if let Some(session) = self.session.lock().map_err(|_| McpError::Poisoned)?.clone() {
            headers.push(("Mcp-Session-Id".to_owned(), session));
        }
        Ok(headers)
    }

    /// POSTs `message`; for a request (`id`), returns its answer.
    async fn post(&self, message: Value, id: Option<u64>) -> Result<Option<Value>, McpError> {
        let body = serde_json::to_vec(&message).map_err(|e| McpError::Protocol(e.to_string()))?;
        let reply = self
            .http
            .post(&self.url, self.headers()?, body)
            .await
            .map_err(McpError::Io)?;
        if reply.body.len() > MAX_LINE {
            return Err(McpError::Protocol(format!(
                "an answer longer than {MAX_LINE} bytes"
            )));
        }
        if let Some(session) = reply.session {
            let plain = !session.is_empty()
                && session.len() <= MAX_SESSION
                && session.bytes().all(|b| (0x21..=0x7e).contains(&b));
            if !plain {
                return Err(McpError::Protocol("a session ID Corral can't use".into()));
            }
            *self.session.lock().map_err(|_| McpError::Poisoned)? = Some(session);
        }
        match reply.status {
            401 | 403 => Err(McpError::Unauthorized(reply.status)),
            404 if self
                .session
                .lock()
                .map_err(|_| McpError::Poisoned)?
                .is_some() =>
            {
                Err(McpError::Closed)
            }
            202 if id.is_none() => Ok(None),
            200..=299 => {
                let Some(id) = id else { return Ok(None) };
                let kind = reply.content_type.to_ascii_lowercase();
                let messages = if kind.starts_with("application/json") {
                    let value: Value = serde_json::from_slice(&reply.body)
                        .map_err(|e| McpError::Protocol(format!("not JSON: {e}")))?;
                    if let Value::Array(batch) = value {
                        batch
                    } else {
                        vec![value]
                    }
                } else if kind.starts_with("text/event-stream") {
                    events(&reply.body)?
                } else {
                    return Err(McpError::Protocol(
                        "an answer that's neither JSON nor an event stream".into(),
                    ));
                };
                // Other messages in a stream (progress, logging, the server's own requests) are
                // for capabilities Corral didn't offer, so they change nothing.
                let answer = messages.iter().filter_map(Value::as_object).find(|m| {
                    m.get("method").is_none() && m.get("id").and_then(Value::as_u64) == Some(id)
                });
                match answer {
                    Some(fields) => answer_of(fields).map(Some),
                    None => Err(McpError::Protocol("no answer to Corral's request".into())),
                }
            }
            status => Err(McpError::Protocol(format!("HTTP {status}"))),
        }
    }
}

/// The JSON messages in an event stream: each event's `data:` lines, joined.
fn events(body: &[u8]) -> Result<Vec<Value>, McpError> {
    let text = std::str::from_utf8(body)
        .map_err(|_| McpError::Protocol("an event stream that isn't text".into()))?;
    let mut messages = Vec::new();
    let mut data: Vec<&str> = Vec::new();
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if !data.is_empty() {
                let joined = data.join("\n");
                messages.push(
                    serde_json::from_str(&joined).map_err(|e| {
                        McpError::Protocol(format!("an event that isn't JSON: {e}"))
                    })?,
                );
                data.clear();
            }
        } else if let Some(rest) = line.strip_prefix("data:") {
            data.push(rest.strip_prefix(' ').unwrap_or(rest));
        }
        // Comments (`:`), `event:`, `id:` and `retry:` lines carry nothing Corral uses.
    }
    Ok(messages)
}

impl Channel for HttpChannel {
    fn request<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Value, McpError>> {
        Box::pin(async move {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            let answer = tokio::time::timeout(timeout, self.post(message, Some(id)))
                .await
                .map_err(|_| McpError::Timeout(method.to_owned()))??
                .ok_or_else(|| McpError::Protocol("no answer to Corral's request".into()))?;
            if method == "initialize"
                && let Some(protocol) = answer.get("protocolVersion").and_then(Value::as_str)
            {
                *self.protocol.lock().map_err(|_| McpError::Poisoned)? = Some(protocol.to_owned());
            }
            Ok(answer)
        })
    }

    fn notify<'a>(&'a self, method: &'a str, params: Value) -> BoxFuture<'a, Result<(), McpError>> {
        Box::pin(async move {
            let message = json!({"jsonrpc": "2.0", "method": method, "params": params});
            tokio::time::timeout(super::DEFAULT_TIMEOUT, self.post(message, None))
                .await
                .map_err(|_| McpError::Timeout(method.to_owned()))??;
            Ok(())
        })
    }
}

/// HTTPS through the system's TLS. Redirects aren't followed, so the token never goes anywhere
/// but the server's own address.
pub struct ReqwestHttp {
    client: reqwest::Client,
}

impl ReqwestHttp {
    /// The client, or why it couldn't be built.
    pub fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.without_url().to_string())?;
        Ok(Self { client })
    }
}

impl Http for ReqwestHttp {
    fn post(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> BoxFuture<'static, Result<HttpReply, String>> {
        let mut request = self.client.post(url).body(body);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        Box::pin(async move {
            let mut response = request
                .send()
                .await
                .map_err(|e| e.without_url().to_string())?;
            let header = |name: &str| {
                response
                    .headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            let content_type = header("content-type").unwrap_or_default();
            let session = header("mcp-session-id");
            let status = response.status().as_u16();
            let mut body = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|e| e.without_url().to_string())?
            {
                body.extend_from_slice(&chunk);
                if body.len() > MAX_LINE {
                    break;
                }
            }
            Ok(HttpReply {
                status,
                content_type,
                session,
                body,
            })
        })
    }
}

impl super::oauth::Fetch for ReqwestHttp {
    fn get(&self, url: &str) -> BoxFuture<'static, Result<super::oauth::Fetched, String>> {
        let request = self.client.get(url).header("Accept", "application/json");
        Box::pin(read_capped(request))
    }

    fn post(
        &self,
        url: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> BoxFuture<'static, Result<super::oauth::Fetched, String>> {
        let request = self
            .client
            .post(url)
            .header("Content-Type", content_type)
            .header("Accept", "application/json")
            .body(body);
        Box::pin(read_capped(request))
    }

    fn challenge(&self, url: &str) -> BoxFuture<'static, Result<Option<String>, String>> {
        // An `initialize` without a token: a server that wants a sign-in answers 401.
        let body = json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": super::PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "Corral", "version": env!("CARGO_PKG_VERSION")},
            },
        });
        let request = self
            .client
            .post(url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .body(body.to_string());
        Box::pin(async move {
            let response = request
                .send()
                .await
                .map_err(|e| e.without_url().to_string())?;
            if response.status().as_u16() != 401 {
                return Ok(None);
            }
            let header = response.headers().get("www-authenticate");
            match header.map(|v| v.to_str()) {
                None => Ok(None),
                Some(Ok(v)) => Ok(Some(v.to_owned())),
                Some(Err(_)) => Err("its WWW-Authenticate header isn't text".into()),
            }
        })
    }
}

/// Sends `request` and reads its answer, at most [`super::oauth::MAX_METADATA`] bytes and one
/// more.
async fn read_capped(request: reqwest::RequestBuilder) -> Result<super::oauth::Fetched, String> {
    let mut response = request
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| e.without_url().to_string())?
    {
        body.extend_from_slice(&chunk);
        if body.len() > super::oauth::MAX_METADATA {
            break;
        }
    }
    Ok(super::oauth::Fetched { status, body })
}
