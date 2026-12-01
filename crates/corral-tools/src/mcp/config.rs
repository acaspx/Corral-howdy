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
    /// A remote address that isn't HTTPS (or plain HTTP to this Mac), or holds a user, password
    /// or fragment.
    #[error(
        "{0}'s address must be https:// (or http:// to this Mac), without a user, password or #"
    )]
    BadUrl(String),
    /// A server name twice.
    #[error("{0} is listed twice")]
    Duplicate(String),
    /// A remote server with both a token and a sign-in.
    #[error("{0} has both a token and a sign-in: keep one")]
    TokenAndSignIn(String),
    /// More than [`MAX_SERVERS`] servers.
    #[error("at most {MAX_SERVERS} MCP servers per agent (got {0})")]
    TooMany(usize),
    /// The list couldn't be written.
    #[error("the MCP server list couldn't be written: {0}")]
    Write(String),
}

/// One MCP server reached over the network (streamable HTTP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteConfig {
    /// Its name in Corral: the `<server>` in `<server>/<tool>`.
    pub name: String,
    /// Its MCP endpoint: HTTPS, or plain HTTP to this Mac only.
    pub url: String,
    /// The Keychain item its bearer token is read from at start, if it takes one.
    pub token: Option<String>,
    /// The Keychain item its OAuth sign-in is kept in, once the user has signed in (ADR-019).
    /// A server has a token or a sign-in, not both.
    pub sign_in: Option<String>,
}

/// An agent's whole list: servers on this Mac and servers over the network.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct McpList {
    /// Servers run on this Mac, over stdio.
    pub servers: Vec<ServerConfig>,
    /// Servers reached over the network.
    pub remotes: Vec<RemoteConfig>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    servers: Vec<ServerFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    remotes: Vec<RemoteFile>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RemoteFile {
    name: String,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sign_in: Option<String>,
}

/// The longest remote address.
const MAX_URL: usize = 2_048;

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

/// An agent's servers on this Mac from their TOML, checked like the whole list.
pub fn servers_from_toml(text: &str) -> Result<Vec<ServerConfig>, McpConfigError> {
    list_from_toml(text).map(|list| list.servers)
}

/// An agent's whole list from its TOML, checked: names unique across both kinds, at most
/// [`MAX_SERVERS`] in all.
pub fn list_from_toml(text: &str) -> Result<McpList, McpConfigError> {
    let file: File =
        toml::from_str(text).map_err(|e| McpConfigError::Parse(e.message().to_owned()))?;
    let total = file.servers.len() + file.remotes.len();
    if total > MAX_SERVERS {
        return Err(McpConfigError::TooMany(total));
    }
    let mut list = McpList::default();
    let mut names: Vec<String> = Vec::with_capacity(total);
    for raw in file.servers {
        let server = checked(raw)?;
        if names.contains(&server.name) {
            return Err(McpConfigError::Duplicate(server.name));
        }
        names.push(server.name.clone());
        list.servers.push(server);
    }
    for raw in file.remotes {
        let remote = checked_remote(raw)?;
        if names.contains(&remote.name) {
            return Err(McpConfigError::Duplicate(remote.name));
        }
        names.push(remote.name.clone());
        list.remotes.push(remote);
    }
    Ok(list)
}

/// `list` as TOML that [`list_from_toml`] reads back the same.
pub fn list_to_toml(list: &McpList) -> Result<String, McpConfigError> {
    let file = File {
        servers: server_files(&list.servers),
        remotes: list
            .remotes
            .iter()
            .map(|r| RemoteFile {
                name: r.name.clone(),
                url: r.url.clone(),
                token: r.token.as_ref().map(|item| format!("{KEYCHAIN}{item}")),
                sign_in: r.sign_in.as_ref().map(|item| format!("{KEYCHAIN}{item}")),
            })
            .collect(),
    };
    toml::to_string(&file).map_err(|e| McpConfigError::Write(e.to_string()))
}

/// `servers` alone as TOML: a list with no remote servers.
pub fn servers_to_toml(servers: &[ServerConfig]) -> Result<String, McpConfigError> {
    let file = File {
        servers: server_files(servers),
        remotes: Vec::new(),
    };
    toml::to_string(&file).map_err(|e| McpConfigError::Write(e.to_string()))
}

fn server_files(servers: &[ServerConfig]) -> Vec<ServerFile> {
    servers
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
        .collect()
}

/// A remote server, checked: a usable name; an HTTPS address, or plain HTTP to this Mac, with
/// no user, password or fragment; a token that names a Keychain item.
fn checked_remote(raw: RemoteFile) -> Result<RemoteConfig, McpConfigError> {
    let name = raw.name;
    if corral_policy::mcp_tool(&name, "tool").is_err() {
        return Err(McpConfigError::BadName(name));
    }
    if !url_ok(&raw.url) {
        return Err(McpConfigError::BadUrl(name));
    }
    let item = |reference: Option<String>, what: &str| match reference {
        None => Ok(None),
        Some(reference) => {
            let Some(item) = reference.strip_prefix(KEYCHAIN) else {
                return Err(McpConfigError::LiteralSecret(format!("{name}'s {what}")));
            };
            if !item_ok(item) {
                return Err(McpConfigError::BadSecretRef(format!("{name}'s {what}")));
            }
            Ok(Some(item.to_owned()))
        }
    };
    let token = item(raw.token, "token")?;
    let sign_in = item(raw.sign_in, "sign-in")?;
    if token.is_some() && sign_in.is_some() {
        return Err(McpConfigError::TokenAndSignIn(name));
    }
    Ok(RemoteConfig {
        name,
        url: raw.url,
        token,
        sign_in,
    })
}

/// Whether `raw` is an address a remote server can have.
fn url_ok(raw: &str) -> bool {
    if raw.len() > MAX_URL {
        return false;
    }
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    let loopback = match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => return false,
    };
    let scheme_ok = url.scheme() == "https" || (url.scheme() == "http" && loopback);
    scheme_ok && url.username().is_empty() && url.password().is_none() && url.fragment().is_none()
}

fn item_ok(item: &str) -> bool {
    !item.is_empty()
        && item.len() <= MAX_ITEM
        && item
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// An MCP server as a manifest names it (M5 item 5): its program by absolute path, not yet
/// pinned to a SHA-256. Checked like a server in an agent's list; pinned when it's added
/// (T23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLaunch {
    /// Its name in Corral: the `<server>` in `<server>/<tool>`.
    pub name: String,
    /// Its program, by absolute path.
    pub program: PathBuf,
    /// The program's arguments.
    pub args: Vec<String>,
    /// Variable name to the Keychain item its value is read from at launch.
    pub secrets: BTreeMap<String, String>,
}

impl ServerLaunch {
    /// This server, its program pinned at `sha256` (lowercase hex, checked when the list is
    /// read).
    pub fn pinned(self, sha256: String) -> ServerConfig {
        ServerConfig {
            name: self.name,
            program: self.program,
            sha256,
            args: self.args,
            secrets: self.secrets,
        }
    }
}

/// A server's name, program, arguments and secrets, checked as an agent's list checks them: a
/// usable name, an absolute program, bounded arguments without NUL, and each secret an
/// `UPPER_CASE` variable Corral doesn't pass on, naming a Keychain item (`keychain:<item>`),
/// never holding the value (T29). An error names the variable, never the value.
pub fn checked_launch(
    name: String,
    program: &str,
    args: Vec<String>,
    secrets: BTreeMap<String, String>,
) -> Result<ServerLaunch, McpConfigError> {
    if corral_policy::mcp_tool(&name, "tool").is_err() {
        return Err(McpConfigError::BadName(name));
    }
    let path = PathBuf::from(program);
    if !path.is_absolute() || program.contains('\0') {
        return Err(McpConfigError::NotAbsolute(name));
    }
    if args.len() > MAX_ARGS
        || args
            .iter()
            .any(|arg| arg.len() > MAX_ARG || arg.contains('\0'))
    {
        return Err(McpConfigError::BadArgs(name));
    }
    if secrets.len() > MAX_SECRETS {
        return Err(McpConfigError::TooManySecrets(name));
    }
    let mut items = BTreeMap::new();
    for (var, reference) in secrets {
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
        if !item_ok(item) {
            return Err(McpConfigError::BadSecretRef(var));
        }
        items.insert(var, item.to_owned());
    }
    Ok(ServerLaunch {
        name,
        program: path,
        args,
        secrets: items,
    })
}

fn checked(raw: ServerFile) -> Result<ServerConfig, McpConfigError> {
    let launch = checked_launch(raw.name, &raw.program, raw.args, raw.secrets)?;
    let hex = raw.sha256.len() == 64
        && raw
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !hex {
        return Err(McpConfigError::BadHash(launch.name));
    }
    Ok(launch.pinned(raw.sha256))
}
