//! An agent's MCP servers (M5 item 6; docs/01 §4, security model T23, T29; TP-MCP-30..36,
//! TP-MAN-05). Each agent's servers are saved as TOML: a name, the program by absolute path, the
//! SHA-256 it had when the user added it, its arguments, and the secrets it gets, as Keychain
//! references only. The hub keeps each agent's servers running, starts them again when the
//! agent's list changes, and puts their tools on the agent's gateway for each run. A server that
//! won't start (a changed program, a secret that can't be read, a broken handshake) is said and
//! skipped; the others still work.

use corral_core::ids::AgentId;
use corral_policy::{Policy, Profile};
use corral_tools::mcp::{
    Connected, Connector, Hub, MAX_SERVERS, McpClient, McpConfigError, ProcessConnector,
    ServerConfig, servers_from_toml, servers_to_toml,
};
use corral_tools::{BoxFuture, ToolGateway};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, duplex};

const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn notes_toml() -> String {
    format!(
        r#"
        [[servers]]
        name = "notes"
        program = "/usr/local/bin/notes-mcp"
        sha256 = "{HASH}"
        args = ["--stdio"]
        secrets = {{ NOTES_TOKEN = "keychain:notes-mcp" }}
        "#
    )
}

// ---- TP-MCP-30: the saved list ----------------------------------------------------------

#[test]
fn tp_mcp_30_an_agent_s_servers_read_and_write_back_the_same() {
    let servers = servers_from_toml(&notes_toml()).expect("valid");
    assert_eq!(servers.len(), 1);
    let notes = &servers[0];
    assert_eq!(notes.name, "notes");
    assert_eq!(notes.program, PathBuf::from("/usr/local/bin/notes-mcp"));
    assert_eq!(notes.sha256, HASH);
    assert_eq!(notes.args, ["--stdio"]);
    assert_eq!(
        notes.secrets,
        BTreeMap::from([("NOTES_TOKEN".to_owned(), "notes-mcp".to_owned())])
    );
    let text = servers_to_toml(&servers).expect("toml");
    assert_eq!(servers_from_toml(&text).expect("reads back"), servers);
    assert_eq!(servers_from_toml("").expect("no servers"), Vec::new());
}

#[test]
fn tp_mcp_30_the_list_is_read_strictly() {
    let server = |extra: &str| {
        format!(
            "[[servers]]\nname = \"notes\"\nprogram = \"/bin/notes\"\nsha256 = \"{HASH}\"\n{extra}"
        )
    };
    let two = format!("{}\n{}", server(""), server(""));
    let cases: Vec<(String, &str)> = vec![
        (server("colour = \"red\""), "an unknown key"),
        (server("").replace("\"notes\"", "\"No tes\""), "a bad name"),
        (
            server("").replace("/bin/notes", "notes"),
            "a relative program",
        ),
        (server("").replace(HASH, "abc"), "a short hash"),
        (
            server("").replace(HASH, &"g".repeat(64)),
            "a hash that isn't hex",
        ),
        (server("args = [\"a\\u0000b\"]"), "a NUL in an argument"),
        (
            server("secrets = { token = \"keychain:x\" }"),
            "a variable that isn't upper case",
        ),
        (
            server("secrets = { PATH = \"keychain:x\" }"),
            "a variable Corral passes on itself",
        ),
        (
            server("secrets = { T = \"keychain:\" }"),
            "an empty reference",
        ),
        (
            server("secrets = { T = \"keychain:a b\" }"),
            "a reference with a space",
        ),
        (two, "a name twice"),
    ];
    for (text, why) in cases {
        assert!(servers_from_toml(&text).is_err(), "{why}: {text}");
    }
    let many: String = (0..=MAX_SERVERS)
        .map(|i| server("").replace("\"notes\"", &format!("\"s{i}\"")))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(matches!(
        servers_from_toml(&many),
        Err(McpConfigError::TooMany(_))
    ));
}

#[test]
fn tp_man_05_a_secret_s_value_is_refused_where_a_reference_belongs() {
    let literal = notes_toml().replace("keychain:notes-mcp", "made-up-notes-token"); // gitleaks:allow
    let error = servers_from_toml(&literal).expect_err("a literal secret");
    assert!(matches!(error, McpConfigError::LiteralSecret(ref var) if var == "NOTES_TOKEN"));
    assert!(
        !error.to_string().contains("made-up-notes-token"),
        "the refusal never repeats the value: {error}"
    );
}

// ---- TP-MCP-31..34: the hub --------------------------------------------------------------

/// Connects to a fake server whose tools are named after the config's arguments; a config
/// named `broken` fails to start.
struct Fakes {
    started: Mutex<Vec<String>>,
}

impl Connector for Fakes {
    fn start(
        &self,
        config: &ServerConfig,
        _cwd: &Path,
    ) -> BoxFuture<'static, Result<Connected, String>> {
        self.started
            .lock()
            .expect("started")
            .push(config.name.clone());
        let (name, tools) = (config.name.clone(), config.args.clone());
        Box::pin(async move {
            if name == "broken" {
                return Err("the handshake failed".into());
            }
            let (client_end, server_end) = duplex(1 << 16);
            let (r, w) = tokio::io::split(client_end);
            let (sr, mut sw) = tokio::io::split(server_end);
            tokio::spawn(async move {
                let mut lines = BufReader::new(sr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let message: Value = serde_json::from_str(&line).expect("json");
                    let Some(id) = message.get("id") else {
                        continue;
                    };
                    let result = match message["method"].as_str() {
                        Some("initialize") => json!({"protocolVersion": "2025-06-18",
                            "capabilities": {}, "serverInfo": {"name": "fake", "version": "1"}}),
                        Some("tools/list") => json!({"tools": tools.iter()
                            .map(|t| json!({"name": t, "inputSchema": {"type": "object"}}))
                            .collect::<Vec<_>>()}),
                        _ => json!({"content": []}),
                    };
                    let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
                    sw.write_all(format!("{reply}\n").as_bytes())
                        .await
                        .expect("write");
                }
            });
            let (client, _) = McpClient::connect(&name, r, w)
                .await
                .map_err(|e| e.to_string())?;
            let tools = client.tools().await.map_err(|e| e.to_string())?;
            Ok(Connected {
                client: Arc::new(client),
                tools,
                process: None,
            })
        })
    }
}

fn config(name: &str, tools: &[&str]) -> ServerConfig {
    ServerConfig {
        name: name.into(),
        program: PathBuf::from("/bin/fake"),
        sha256: HASH.into(),
        args: tools.iter().map(|t| (*t).to_owned()).collect(),
        secrets: BTreeMap::new(),
    }
}

fn hub() -> (Arc<Hub>, Arc<Fakes>) {
    let fakes = Arc::new(Fakes {
        started: Mutex::new(Vec::new()),
    });
    (Hub::new(fakes.clone()), fakes)
}

fn offered(hub: &Hub, agent: &AgentId) -> (Vec<String>, Vec<String>) {
    let mut gateway = ToolGateway::new();
    let skipped = hub.offer(agent, &mut gateway, &Policy::new(Profile::default()));
    (
        gateway.offered().into_iter().map(|t| t.wire_name).collect(),
        skipped,
    )
}

#[tokio::test]
async fn tp_mcp_31_an_agent_gets_its_own_servers_tools_and_no_one_else_s() {
    let (hub, _) = hub();
    let (grok, claude) = (AgentId::from("grok"), AgentId::from("claude"));
    hub.set(
        &grok,
        Path::new("/tmp"),
        vec![config("notes", &["search"]), config("cal", &["today"])],
    )
    .await;
    assert_eq!(
        offered(&hub, &grok).0,
        ["mcp_cal_today", "mcp_notes_search"]
    );
    assert_eq!(offered(&hub, &claude).0, Vec::<String>::new());
}

#[tokio::test]
async fn tp_mcp_32_a_server_that_won_t_start_is_said_and_the_others_still_work() {
    let (hub, _) = hub();
    let grok = AgentId::from("grok");
    hub.set(
        &grok,
        Path::new("/tmp"),
        vec![config("broken", &["x"]), config("notes", &["search"])],
    )
    .await;
    let (tools, said) = offered(&hub, &grok);
    assert_eq!(tools, ["mcp_notes_search"]);
    assert!(
        said.iter()
            .any(|s| s.contains("broken") && s.contains("handshake")),
        "{said:?}"
    );
    assert_eq!(hub.problems(&grok).len(), 1);
}

#[tokio::test]
async fn tp_mcp_33_a_changed_list_starts_the_servers_again_and_moves_the_version_on() {
    let (hub, fakes) = hub();
    let grok = AgentId::from("grok");
    let before = hub.version(&grok);
    hub.set(&grok, Path::new("/tmp"), vec![config("notes", &["search"])])
        .await;
    let first = hub.version(&grok);
    assert!(first > before);
    hub.set(
        &grok,
        Path::new("/tmp"),
        vec![config("notes", &["search", "create"])],
    )
    .await;
    assert!(
        hub.version(&grok) > first,
        "so the agent is built again for its next run"
    );
    assert_eq!(
        offered(&hub, &grok).0,
        ["mcp_notes_create", "mcp_notes_search"]
    );
    hub.set(&grok, Path::new("/tmp"), Vec::new()).await;
    assert_eq!(
        offered(&hub, &grok).0,
        Vec::<String>::new(),
        "removed servers offer nothing"
    );
    assert_eq!(*fakes.started.lock().expect("started"), ["notes", "notes"]);
}

#[tokio::test]
async fn tp_mcp_34_the_same_list_again_starts_nothing() {
    let (hub, fakes) = hub();
    let grok = AgentId::from("grok");
    hub.set(&grok, Path::new("/tmp"), vec![config("notes", &["search"])])
        .await;
    let version = hub.version(&grok);
    hub.set(&grok, Path::new("/tmp"), vec![config("notes", &["search"])])
        .await;
    assert_eq!(hub.version(&grok), version);
    assert_eq!(fakes.started.lock().expect("started").len(), 1);
}

// ---- TP-MCP-35..36: starting a real server -----------------------------------------------

fn lookup(found: &'static [(&'static str, &'static str)]) -> corral_tools::mcp::SecretLookup {
    Arc::new(move |item: &str| {
        found
            .iter()
            .find(|(name, _)| *name == item)
            .map(|(_, value)| (*value).to_owned())
            .ok_or_else(|| format!("no Keychain item {item}"))
    })
}

#[tokio::test]
async fn tp_mcp_35_a_secret_that_can_t_be_read_keeps_the_server_from_starting() {
    let connector = ProcessConnector::new(lookup(&[]), Vec::new());
    let mut notes = config("notes", &[]);
    notes.program = PathBuf::from("/usr/bin/env");
    notes.secrets = BTreeMap::from([("NOTES_TOKEN".into(), "notes-mcp".into())]);
    let Err(why) = connector.start(&notes, Path::new("/tmp")).await else {
        panic!("started without its secret");
    };
    assert!(why.contains("NOTES_TOKEN"), "{why}");
}

#[tokio::test]
async fn tp_mcp_36_a_changed_program_keeps_the_server_from_starting() {
    let connector =
        ProcessConnector::new(lookup(&[("notes-mcp", "made-up-notes-token")]), Vec::new()); // gitleaks:allow
    let mut notes = config("notes", &[]);
    notes.program = PathBuf::from("/usr/bin/env");
    notes.sha256 = "0".repeat(64);
    let Err(why) = connector.start(&notes, Path::new("/tmp")).await else {
        panic!("a changed program started");
    };
    assert!(why.contains("changed"), "{why}");
    assert!(!why.contains("made-up-notes-token"));
}

// ---- TP-MCP-37: quitting -----------------------------------------------------------------

#[tokio::test]
async fn tp_mcp_37_killing_every_server_leaves_no_tools() {
    let (hub, _) = hub();
    let grok = AgentId::from("grok");
    hub.set(&grok, Path::new("/tmp"), vec![config("notes", &["search"])])
        .await;
    let version = hub.version(&grok);
    hub.kill_all();
    assert_eq!(offered(&hub, &grok).0, Vec::<String>::new());
    assert!(
        hub.version(&grok) > version,
        "an agent built afterwards has none"
    );
}
