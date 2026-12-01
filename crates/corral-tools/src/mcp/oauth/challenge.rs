//! The `Bearer` challenge in a 401's `WWW-Authenticate` header (RFC 6750 §3, RFC 9728 §5.1):
//! where the server's metadata is, the scopes it wants, and the error. Other schemes are skipped.

/// The longest header read, in bytes; a longer one isn't a challenge Corral uses.
const MAX_HEADER: usize = 8 * 1024;

/// A `Bearer` challenge's parameters, as sent (untrusted).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Challenge {
    /// `resource_metadata`: the address of the server's Protected Resource Metadata.
    pub resource_metadata: Option<String>,
    /// `scope`: the scopes the server wants, space-separated.
    pub scope: Option<String>,
    /// `error`, e.g. `insufficient_scope`.
    pub error: Option<String>,
}

impl Challenge {
    /// The `Bearer` challenge in `header`, if it has one.
    pub fn parse(header: &str) -> Option<Self> {
        if header.len() > MAX_HEADER {
            return None;
        }
        let mut found: Option<Challenge> = None;
        let mut in_bearer = false;
        let mut rest = header;
        loop {
            rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
            if rest.is_empty() {
                break;
            }
            let (word, after) = token(rest);
            if word.is_empty() {
                // Not a token: skip a character so a stray one can't stall the loop.
                rest = rest.get(rest.chars().next().map_or(1, char::len_utf8)..)?;
                continue;
            }
            let after_spaces = after.trim_start();
            if let Some(value_text) = after_spaces.strip_prefix('=') {
                // A parameter of the current scheme.
                let (value, left) = value(value_text.trim_start())?;
                if in_bearer {
                    let challenge = found.get_or_insert_with(Challenge::default);
                    match word.to_ascii_lowercase().as_str() {
                        "resource_metadata" => challenge.resource_metadata = Some(value),
                        "scope" => challenge.scope = Some(value),
                        "error" => challenge.error = Some(value),
                        _ => {}
                    }
                }
                rest = left;
            } else {
                // A new scheme. Only the first Bearer challenge counts.
                if in_bearer || found.is_some() {
                    in_bearer = false;
                    if found.is_some() {
                        break;
                    }
                }
                if word.eq_ignore_ascii_case("bearer") {
                    in_bearer = true;
                    found.get_or_insert_with(Challenge::default);
                }
                rest = after;
            }
        }
        found
    }
}

/// The token at the start of `text` (RFC 9110 `tchar`s), and what follows it.
fn token(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)))
        .unwrap_or(text.len());
    text.split_at(end)
}

/// A parameter's value at the start of `text`, a quoted string or a token, and what follows.
fn value(text: &str) -> Option<(String, &str)> {
    if let Some(quoted) = text.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = quoted.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => return Some((out, quoted.get(i + 1..)?)),
                '\\' => out.push(chars.next()?.1),
                c => out.push(c),
            }
        }
        None
    } else {
        let end = text
            .find(|c: char| c == ',' || c.is_whitespace())
            .unwrap_or(text.len());
        let (value, rest) = text.split_at(end);
        Some((value.to_owned(), rest))
    }
}
