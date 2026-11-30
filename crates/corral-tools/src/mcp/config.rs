//! An agent's MCP servers as they're saved (TP-MCP-30, TP-MAN-05; security model T23, T29):
//!
//! ```toml
//! [[servers]]
//! name    = "notes"                       # 1 to 64 of a-z, 0-9, - and _
//! program = "/usr/local/bin/notes-mcp"    # by absolute path
//! sha256  = "…"                           # the program's SHA-256 when the user added it
//! args    = ["--stdio"]
//! secrets = { NOTES_TOKEN = "keychain:notes-mcp" }   # a Keychain item, never the value
//! ```
//!
//! Read strictly: unknown keys, bad names, a relative program, a hash that isn't 64 hex digits,
//! a NUL in an argument, a variable that isn't `UPPER_CASE` or is one Corral passes on itself,
//! a reference that isn't `keychain:<item>`, a name twice and more than [`MAX_SERVERS`] servers
//! are refused. A literal secret is refused without repeating it.

use super::PASSED_ON;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The most MCP servers one agent has.
pub const MAX_SERVERS: usize = 16;
/// The most arguments a server's program takes.
pub const MAX_ARGS: usize = 64;
/// The most secrets one server gets.
pub const MAX_SECRETS: usize = 16;
/// The longest argument, in bytes.
const MAX_ARG: usize = 4 * 1024;
/// The longest Keychain item name.
const MAX_ITEM: usize = 128;
/// How a secret names its Keychain item.
const KEYCHAIN: &str = "keychain:";

/// One MCP server an agent has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Its name in Corral: the `<server>` in `<server>/<tool>`.
    pub name: String,
    /// Its program, by absolute path.
    pub program: PathBuf,
    /// The program's SHA-256 when the user added it, lowercase hex.
    pub sha256: String,
    /// The program's arguments.
    pub args: Vec<String>,
    /// Variable name to the Keychain item its value is read from at launch.
    pub secrets: BTreeMap<String, String>,
}

/// Why an agent's server list couldn't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum McpConfigError {
    /// Not valid TOML, or an unknown key.
    #[error("the MCP server list couldn't be read: {0}")]
    Parse(String),
    /// A server name Corral can't use.
    #[error("{0:?} isn't a server name Corral can use (1 to 64 of a-z, 0-9, - and _)")]
    BadName(String),
    /// A program not named by absolute path.
    #[error("{0}'s program must be named by absolute path")]
    NotAbsolute(String),
    /// A hash that isn't 64 lowercase hex digits.
    #[error("{0}'s sha256 must be 64 lowercase hex digits")]
    BadHash(String),
    /// Too many arguments, one too long, or one with a NUL.
    #[error("{0}'s arguments: at most {MAX_ARGS}, each at most 4 KB, without NUL")]
    BadArgs(String),
    /// A variable that isn't `UPPER_CASE`, or one Corral passes on itself.
    #[error("{0:?} can't be a secret's variable (UPPER_CASE, not one Corral passes on)")]
    BadSecretName(String),
    /// A value where a `keychain:<item>` reference belongs. The value is never repeated.
    #[error("{0} must name a Keychain item (keychain:<item>), not hold the secret")]
    LiteralSecret(String),
    /// A reference whose item name is empty, too long or not plain.
    #[error("{0}'s Keychain item must be 1 to 128 of letters, digits, ., - and _")]
    BadSecretRef(String),
    /// More than [`MAX_SECRETS`] secrets for one server.
    #[error("{0} has more than {MAX_SECRETS} secrets")]
    TooManySecrets(String),
    /// A server name twice.
    #[error("{0} is listed twice")]
    Duplicate(String),
    /// More than [`MAX_SERVERS`] servers.
    #[error("at most {MAX_SERVERS} MCP servers per agent (got {0})")]
    TooMany(usize),
    /// The list couldn't be written.
    #[error("the MCP server list couldn't be written: {0}")]
    Write(String),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    servers: Vec<ServerFile>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ServerFile {
    name: String,
    program: String,
    sha256: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    secrets: BTreeMap<String, String>,
}

/// An agent's servers from their TOML, checked.
pub fn servers_from_toml(text: &str) -> Result<Vec<ServerConfig>, McpConfigError> {
    let file: File =
        toml::from_str(text).map_err(|e| McpConfigError::Parse(e.message().to_owned()))?;
    if file.servers.len() > MAX_SERVERS {
        return Err(McpConfigError::TooMany(file.servers.len()));
    }
    let mut servers: Vec<ServerConfig> = Vec::with_capacity(file.servers.len());
    for raw in file.servers {
        let server = checked(raw)?;
        if servers.iter().any(|s| s.name == server.name) {
            return Err(McpConfigError::Duplicate(server.name));
        }
        servers.push(server);
    }
    Ok(servers)
}

/// `servers` as TOML that [`servers_from_toml`] reads back the same.
pub fn servers_to_toml(servers: &[ServerConfig]) -> Result<String, McpConfigError> {
    let file = File {
        servers: servers
            .iter()
            .map(|s| ServerFile {
                name: s.name.clone(),
                program: s.program.display().to_string(),
                sha256: s.sha256.clone(),
                args: s.args.clone(),
                secrets: s
                    .secrets
                    .iter()
                    .map(|(var, item)| (var.clone(), format!("{KEYCHAIN}{item}")))
                    .collect(),
            })
            .collect(),
    };
    toml::to_string(&file).map_err(|e| McpConfigError::Write(e.to_string()))
}

fn checked(raw: ServerFile) -> Result<ServerConfig, McpConfigError> {
    let name = raw.name;
    if corral_policy::mcp_tool(&name, "tool").is_err() {
        return Err(McpConfigError::BadName(name));
    }
    let program = PathBuf::from(&raw.program);
    if !program.is_absolute() || raw.program.contains('\0') {
        return Err(McpConfigError::NotAbsolute(name));
    }
    let hex = raw.sha256.len() == 64
        && raw
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !hex {
        return Err(McpConfigError::BadHash(name));
    }
    if raw.args.len() > MAX_ARGS
        || raw
            .args
            .iter()
            .any(|arg| arg.len() > MAX_ARG || arg.contains('\0'))
    {
        return Err(McpConfigError::BadArgs(name));
    }
    if raw.secrets.len() > MAX_SECRETS {
        return Err(McpConfigError::TooManySecrets(name));
    }
    let mut secrets = BTreeMap::new();
    for (var, reference) in raw.secrets {
        let var_ok = var.len() <= 64
            && var
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_uppercase() || b == b'_')
            && var
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            && !PASSED_ON.contains(&var.as_str());
        if !var_ok {
            return Err(McpConfigError::BadSecretName(var));
        }
        let Some(item) = reference.strip_prefix(KEYCHAIN) else {
            return Err(McpConfigError::LiteralSecret(var));
        };
        let item_ok = !item.is_empty()
            && item.len() <= MAX_ITEM
            && item
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        if !item_ok {
            return Err(McpConfigError::BadSecretRef(var));
        }
        secrets.insert(var, item.to_owned());
    }
    Ok(ServerConfig {
        name,
        program,
        sha256: raw.sha256,
        args: raw.args,
        secrets,
    })
}
