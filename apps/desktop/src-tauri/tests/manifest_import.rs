//! The main window's imported agents (M5 item 5; TP-MAN-08, 09). The window sees each imported
//! agent read-only, as its manifest says: the manifest is the source, and a change is a
//! re-import. A manifest's name can't be one the corral's other agents go by.

use corral_adapters::catalog::CliAgent;
use corral_core::agent_name::AgentName;
use corral_core::ids::AgentId;
use corral_desktop_lib::agent_manifests::{AgentManifests, ChangeView, CustomAgentView};
use corral_desktop_lib::agent_names::AgentNames;
use corral_desktop_lib::custom_agents::taken_names;
use corral_secrets::{MemoryMcpSecrets, Provider};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-import-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("clear");
        }
        std::fs::create_dir_all(&path).expect("scratch");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover temp folder only costs disk space.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A 1 × 1 PNG.
const PNG: [u8; 33] = [
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89,
];

fn import(manifests: &AgentManifests, from: &Path, program: &Path) {
    let path = from.join("scout.corral-agent.toml");
    std::fs::write(
        &path,
        format!(
            r#"name     = "Scout"
adapter  = "native"
provider = "anthropic"
model    = "claude-haiku-5-5"
persona  = "You research topics."
icon     = "scout.png"

[[mcp_servers]]
name    = "notes"
command = "{}"

[policy]
profile = "researcher"

[profiles.researcher]
sandbox_roots = ["~/Corral/Scout"]
rules = [{{ class = "write.local", decision = "allow" }}]

[budget]
per_run_usd = 0.05
"#,
            program.display()
        ),
    )
    .expect("manifest");
    std::fs::write(from.join("scout.png"), PNG).expect("icon");
    let preview = manifests.preview(&path, &[]).expect("preview");
    manifests.import(&preview.ticket).expect("import");
}

struct World {
    _scratch: Scratch,
    from: PathBuf,
    program: PathBuf,
    agents: PathBuf,
    manifests: AgentManifests,
}

fn world() -> World {
    let scratch = Scratch::new();
    let from = scratch.0.join("downloads");
    std::fs::create_dir_all(&from).expect("downloads");
    let program = scratch.0.join("notes-mcp");
    std::fs::write(&program, "#!/bin/sh\necho notes\n").expect("program");
    let agents = scratch.0.join("agents");
    let manifests = AgentManifests::new(&agents, Arc::new(MemoryMcpSecrets::default()));
    World {
        _scratch: scratch,
        from,
        program,
        agents,
        manifests,
    }
}

// ---- TP-MAN-08: what the window shows ----------------------------------------------------

#[test]
fn tp_man_08_no_imported_agents_is_an_empty_list() {
    let w = world();
    assert_eq!(w.manifests.views(&[Provider::Anthropic]), Ok(Vec::new()));
}

#[test]
fn tp_man_08_an_imported_agent_shows_as_its_manifest_says() {
    let w = world();
    import(&w.manifests, &w.from, &w.program);
    let views = w.manifests.views(&[Provider::Anthropic]).expect("views");
    let [scout]: [CustomAgentView; 1] = views.try_into().expect("one agent");
    assert_eq!(scout.agent, "custom-scout");
    assert_eq!(scout.name, "Scout");
    assert_eq!(scout.provider, "Anthropic");
    assert_eq!(scout.model, "claude-haiku-5-5");
    assert_eq!(scout.persona, "You research topics.");
    assert!(scout.has_icon);
    assert!(scout.key_connected);
    // What it can do, against the defaults, as its import showed.
    assert!(
        scout
            .items
            .iter()
            .any(|item| item.text.contains("Runs on Anthropic") && item.change == ChangeView::Added),
        "{:?}",
        scout.items
    );
    assert!(
        scout.items.iter().any(|item| item.text.contains("$0.05")),
        "{:?}",
        scout.items
    );
    // Its servers as pinned at import.
    assert_eq!(scout.servers.len(), 1);
    assert_eq!(scout.servers[0].name, "notes");
    assert_eq!(scout.servers[0].program, w.program.display().to_string());
    assert_eq!(scout.servers[0].sha256.len(), 64);

    let without = w.manifests.views(&[Provider::Xai]).expect("views");
    assert!(!without[0].key_connected, "its key isn't connected");
}

#[test]
fn tp_man_08_a_manifest_that_can_t_be_read_is_an_error_never_skipped() {
    let w = world();
    import(&w.manifests, &w.from, &w.program);
    std::fs::write(
        w.agents.join("custom-scout").join("corral-agent.toml"),
        "name = \"Scout\"\nunknown = 1\n",
    )
    .expect("broken");
    let err = w.manifests.views(&[]).expect_err("an error");
    assert!(err.contains("can't be used"), "{err}");
}

// ---- TP-MAN-09: names a manifest can't take ----------------------------------------------

#[test]
fn tp_man_09_a_manifest_can_t_take_a_name_the_corral_s_agents_go_by() {
    let names = AgentNames::default();
    assert_eq!(
        taken_names(&names, &[]),
        ["Grok", "GPT", "Claude", "Muse Spark"]
    );
    names
        .set(
            &AgentId::from("grok"),
            Some(AgentName::new("Scout").expect("a name")),
        )
        .expect("renamed");
    let taken = taken_names(&names, &[CliAgent::ClaudeCode]);
    assert_eq!(
        taken,
        ["Scout", "GPT", "Claude", "Muse Spark", "Claude Code"]
    );
}
