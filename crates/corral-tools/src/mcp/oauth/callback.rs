//! The loopback callback (ADR-019; RFC 8252 §7.3; TP-MCP-92): a listener on 127.0.0.1, on a port
//! the system picks, for one sign-in. Only `GET /callback` carrying this sign-in's `state` ends
//! the wait: anything else gets a page and the wait goes on, so a stale tab or another page
//! can't end it. Every answer is a static page with no script, `default-src 'none'`, `no-store`
//! and no referrer. The listener closes when the wait ends.

use super::{OAuthError, Pending};
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The callback's path.
pub const CALLBACK_PATH: &str = "/callback";
/// The most of a request read: its request line and headers.
const REQUEST_LIMIT: usize = 8 * 1024;
/// How long one connection may take to send its request.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// A listener waiting for one sign-in's answer.
pub struct Callback {
    listener: TcpListener,
    port: u16,
}

impl Callback {
    /// Listens on 127.0.0.1 on a port the system picks.
    pub async fn bind() -> Result<Self, OAuthError> {
        let fail = |e: std::io::Error| {
            OAuthError::Unreachable(format!("couldn't listen for the sign-in: {e}"))
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(fail)?;
        let port = listener.local_addr().map_err(fail)?.port();
        Ok(Self { listener, port })
    }

    /// The address the sign-in service sends the browser back to.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", self.port)
    }

    /// The code in `pending`'s answer, once it comes and checks out, or why not. Gives up after
    /// `timeout`.
    pub async fn wait(self, pending: &Pending, timeout: Duration) -> Result<String, OAuthError> {
        match tokio::time::timeout(timeout, self.serve(pending)).await {
            Ok(result) => result,
            Err(_) => Err(OAuthError::TimedOut),
        }
    }

    async fn serve(&self, pending: &Pending) -> Result<String, OAuthError> {
        loop {
            let (mut stream, _) = self.listener.accept().await.map_err(|e| {
                OAuthError::Unreachable(format!("the sign-in listener failed: {e}"))
            })?;
            let Some(head) = read_head(&mut stream).await else {
                continue;
            };
            let Some(query) = callback_query(&head) else {
                answer(
                    &mut stream,
                    &page(
                        "404 Not Found",
                        "Not found",
                        "This page is only for signing in to Corral.",
                    ),
                )
                .await;
                continue;
            };
            if !pending.is_for(query) {
                answer(
                    &mut stream,
                    &page(
                        "400 Bad Request",
                        "Corral didn't sign in",
                        "This sign-in link is out of date. Go back to Corral and choose Sign in again.",
                    ),
                )
                .await;
                continue;
            }
            return match pending.code(query) {
                Ok(code) => {
                    answer(
                        &mut stream,
                        &page(
                            "200 OK",
                            "Signed in",
                            "Corral has the sign-in. You can close this tab and go back to Corral.",
                        ),
                    )
                    .await;
                    Ok(code)
                }
                Err(e) => {
                    answer(
                        &mut stream,
                        &page(
                            "400 Bad Request",
                            "Corral didn't sign in",
                            "Sign-in didn't finish. You can close this tab and go back to Corral.",
                        ),
                    )
                    .await;
                    Err(e)
                }
            };
        }
    }
}

/// The query of a `GET /callback` request line, or `None` for anything else.
fn callback_query(head: &str) -> Option<&str> {
    let line = head.lines().next()?;
    let mut parts = line.split(' ');
    let (Some("GET"), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if !version.starts_with("HTTP/") {
        return None;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    (path == CALLBACK_PATH).then_some(query)
}

/// A request's line and headers, up to [`REQUEST_LIMIT`] bytes and [`READ_TIMEOUT`].
async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    let read = async {
        while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < REQUEST_LIMIT {
            let n = stream.read(&mut buf).await.ok()?;
            if n == 0 {
                break;
            }
            head.extend_from_slice(&buf[..n]);
        }
        Some(())
    };
    tokio::time::timeout(READ_TIMEOUT, read).await.ok()??;
    String::from_utf8(head).ok()
}

/// Sends `page` and closes. A browser that went away is fine: the sign-in goes on without it.
async fn answer(stream: &mut TcpStream, page: &str) {
    // The page is a courtesy: the sign-in's outcome doesn't depend on it, so a failure is only
    // said.
    let sent = match stream.write_all(page.as_bytes()).await {
        Ok(()) => stream.shutdown().await,
        Err(e) => Err(e),
    };
    if let Err(e) = sent {
        eprintln!("corral: the sign-in page didn't reach the browser: {e}");
    }
}

/// A static page: no script, nothing loaded, not cached, no referrer.
fn page(status: &str, title: &str, message: &str) -> String {
    let body = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title></head>\
         <body style=\"font:16px -apple-system,system-ui,sans-serif;margin:4rem auto;max-width:28rem\">\
         <h1 style=\"font-size:20px\">{title}</h1><p>{message}</p></body></html>"
    );
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
