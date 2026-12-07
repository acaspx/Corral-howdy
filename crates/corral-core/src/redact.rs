//! Redaction (security model T6, TP-SEC-04; security review 2026-12-03, open item 2). Keys come
//! only from the Keychain at call time and are never written down. This is the net under that
//! rule: text shaped like a provider key, an access token or a bearer credential becomes
//! [`REDACTED`] before Corral writes it, in case a provider's error, an agent's output or a tool's
//! result repeats one. The event store runs every event through it (TP-SEC-01), so the history
//! and the traces exported from it are both covered.
//!
//! It matches shapes, never the keys themselves, so it needs no secret to work. It only removes:
//! JSON stays JSON, ordinary words stay, and redacting twice changes nothing more.

use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

/// What a redacted key or token reads as.
pub const REDACTED: &str = "[redacted]";

/// Provider keys and tokens by their prefixes: Anthropic, OpenAI, xAI, Meta, Google, GitHub, and
/// JSON Web Tokens (the ChatGPT plan's and MCP servers' access tokens). The 20-character minimum
/// keeps model names (`sk-8`) and words (`risk-free`) out.
static SHAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x)
        \b(?:
            sk-ant-[A-Za-z0-9_-]{20,}
          | sk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}
          | xai-[A-Za-z0-9_-]{20,}
          | mma-[A-Za-z0-9_-]{20,}
          | AIza[A-Za-z0-9_-]{30,}
          | gh[pousr]_[A-Za-z0-9]{30,}
          | github_pat_[A-Za-z0-9_]{30,}
          | eyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}
        )",
    )
    .unwrap_or_else(|e| unreachable!("the key shapes are a fixed, valid pattern: {e}"))
});

/// `Bearer <credential>`, in any case: the scheme stays, the credential goes.
static BEARER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]{16,}")
        .unwrap_or_else(|e| unreachable!("the bearer pattern is fixed and valid: {e}"))
});

/// `text` with every key, token and bearer credential replaced by [`REDACTED`]. Borrows `text`
/// when there's nothing to redact.
pub fn redact(text: &str) -> Cow<'_, str> {
    let shapes = SHAPES.replace_all(text, REDACTED);
    let bearer = BEARER.replace_all(&shapes, format!("$1 {REDACTED}").as_str());
    if let Cow::Owned(both) = bearer {
        return Cow::Owned(both);
    }
    shapes
}
