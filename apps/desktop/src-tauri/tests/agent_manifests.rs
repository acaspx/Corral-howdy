//! Importing a custom agent manifest (M5 item 5; security model T7, T23, T29; TP-MAN-02..04,
//! 07). Importing is two steps: a preview reads the manifest the user picked, checks it, sums up
//! what the agent could do and pins each MCP program's SHA-256, and adds nothing; the import,
//! for that preview only, checks the file and the programs are still what was shown, then keeps
//! the manifest, the pinned servers and the icon in the agent's own folder.

use corral_desktop_lib::agent_manifests::{AgentManifests, ChangeView, ManifestPreview};
use corral_secrets::{McpSecrets, MemoryMcpSecrets, Secret};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-manifests-{}-{}",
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

struct World {
    scratch: Scratch,
    /// Where the user's manifest is.
    from: PathBuf,
    /// The MCP server's program.
    program: PathBuf,
    manifests: AgentManifests,
    secrets: Arc<MemoryMcpSecrets>,
}

fn manifest_text(program: &Path, model: &str) -> String {
    format!(
        r#"name     = "Scout"
adapter  = "native"
provider = "anthropic"
model    = "{model}"
persona  = "You research topics."
icon     = "scout.png"

[[mcp_servers]]
name    = "notes"
command = "{}"
secrets = {{ NOTES_TOKEN = "keychain:notes-mcp" }}

[policy]
profile = "researcher"

[profiles.researcher]
sandbox_roots = ["~/Corral/Scout"]
rules = [{{ class = "write.local", decision = "allow" }}]
"#,
        program.display()
    )
}

fn world() -> World {
    let scratch = Scratch::new();
    let from = scratch.0.join("downloads");
    std::fs::create_dir_all(&from).expect("downloads");
    let program = scratch.0.join("bin").join("notes-mcp");
    std::fs::create_dir_all(program.parent().expect("bin")).expect("bin");
    std::fs::write(&program, "#!/bin/sh\necho notes\n").expect("program");
    std::fs::write(
        from.join("scout.corral-agent.toml"),
        manifest_text(&program, "claude-opus-5-5"),
    )
    .expect("manifest");
    std::fs::write(from.join("scout.png"), PNG).expect("icon");
    let secrets = Arc::new(MemoryMcpSecrets::default());
    let manifests = AgentManifests::new(scratch.0.join("agents"), secrets.clone());
    World {
        from,
        program,
        manifests,
        secrets,
        scratch,
    }
}

fn picked(w: &World) -> PathBuf {
    w.from.join("scout.corral-agent.toml")
}

fn builtins() -> Vec<String> {
    vec![
        "Grok".into(),
        "Claude".into(),
        "GPT".into(),
        "Muse Spark".into(),
    ]
}

fn preview(w: &World) -> ManifestPreview {
    w.manifests
        .preview(&picked(w), &builtins())
        .expect("a preview")
}

fn agents_dir_is_empty(w: &World) -> bool {
    std::fs::read_dir(w.scratch.0.join("agents")).map_or(true, |mut d| d.next().is_none())
}

// ---- TP-MAN-02: preview, then import ------------------------------------------------------

#[test]
fn tp_man_02_a_preview_sums_up_the_agent_and_adds_nothing() {
    let w = world();
    let p = preview(&w);
    assert_eq!(p.name, "Scout");
    assert_eq!(p.agent, "custom-scout");
    assert_eq!(p.provider, "Anthropic");
    assert_eq!(p.model, "claude-opus-5-5");
    assert!(!p.replaces);
    assert!(p.widens);
    assert!(
        p.items
            .iter()
            .any(|i| i.text.contains("write.local") && i.change == ChangeView::Wider)
    );
    assert_eq!(p.servers.len(), 1);
    assert_eq!(p.servers[0].program, w.program.display().to_string());
    assert_eq!(p.servers[0].sha256.len(), 64);
    assert!(p.has_icon);
    assert_eq!(
        p.missing_secrets,
        ["notes-mcp"],
        "its secret isn't in the Keychain yet"
    );
    assert!(agents_dir_is_empty(&w), "a preview adds nothing");
}

#[test]
fn tp_man_02_importing_a_preview_keeps_the_agent_in_its_own_folder() {
    let w = world();
    let p = preview(&w);
    let imported = w.manifests.import(&p.ticket).expect("imported");
    assert_eq!(imported.agent, "custom-scout");
    let folder = w.scratch.0.join("agents").join("custom-scout");
    assert_eq!(
        std::fs::read_to_string(folder.join("corral-agent.toml")).expect("manifest"),
        manifest_text(&w.program, "claude-opus-5-5")
    );
    let servers = std::fs::read_to_string(folder.join("mcp-servers.toml")).expect("pins");
    assert!(servers.contains(&p.servers[0].sha256), "{servers}");
    assert!(servers.contains("keychain:notes-mcp"), "{servers}");
    assert_eq!(std::fs::read(folder.join("icon.png")).expect("icon"), PNG);
    let listed = w.manifests.list().expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].agent, "custom-scout");
    assert_eq!(listed[0].manifest.name.as_str(), "Scout");
    assert!(
        w.manifests.import(&p.ticket).is_err(),
        "a preview imports once"
    );
    assert!(
        w.manifests.import("made-up").is_err(),
        "only a preview's ticket"
    );
}

#[test]
fn tp_man_02_a_manifest_or_program_that_changed_since_the_preview_isn_t_imported() {
    let w = world();
    let p = preview(&w);
    std::fs::write(
        picked(&w),
        manifest_text(&w.program, "claude-opus-5-5").replace("write.local", "net.write"),
    )
    .expect("edited");
    let err = w.manifests.import(&p.ticket).expect_err("changed");
    assert!(err.contains("changed"), "{err}");
    assert!(agents_dir_is_empty(&w));

    let w = world();
    let p = preview(&w);
    std::fs::write(&w.program, "#!/bin/sh\necho swapped\n").expect("swapped");
    let err = w.manifests.import(&p.ticket).expect_err("program changed");
    assert!(err.contains("notes"), "{err}");
    assert!(agents_dir_is_empty(&w));
}

#[test]
fn tp_man_02_reimporting_an_agent_is_summed_up_against_it() {
    let w = world();
    let p = preview(&w);
    w.manifests.import(&p.ticket).expect("imported");
    std::fs::write(
        picked(&w),
        manifest_text(&w.program, "claude-opus-5-5").replace(
            "{ class = \"write.local\", decision = \"allow\" }",
            "{ class = \"write.local\", decision = \"ask\" }",
        ),
    )
    .expect("narrower");
    let again = preview(&w);
    assert!(again.replaces);
    assert!(!again.widens, "{:#?}", again.items);
    assert!(
        again
            .items
            .iter()
            .any(|i| i.text.contains("write.local") && i.change == ChangeView::Narrower)
    );
}

// ---- TP-MAN-03: the model ------------------------------------------------------------------

#[test]
fn tp_man_03_a_model_corral_has_no_price_for_is_refused() {
    let w = world();
    std::fs::write(picked(&w), manifest_text(&w.program, "claude-made-up-9")).expect("manifest");
    let err = w
        .manifests
        .preview(&picked(&w), &builtins())
        .expect_err("unknown model");
    assert!(err.contains("claude-made-up-9"), "{err}");
    let gpt = manifest_text(&w.program, "gpt-5").replace("\"anthropic\"", "\"openai\"");
    std::fs::write(picked(&w), gpt).expect("manifest");
    let err = w
        .manifests
        .preview(&picked(&w), &builtins())
        .expect_err("no prices");
    assert!(err.contains("OpenAI"), "{err}");
}

// ---- TP-MAN-04: programs pinned -------------------------------------------------------------

#[test]
fn tp_man_04_a_program_that_isn_t_there_is_refused() {
    let w = world();
    std::fs::remove_file(&w.program).expect("gone");
    let err = w
        .manifests
        .preview(&picked(&w), &builtins())
        .expect_err("no program");
    assert!(err.contains("notes"), "{err}");
}

// ---- TP-MAN-07: what the preview reads ------------------------------------------------------

#[test]
fn tp_man_07_a_name_already_taken_is_refused() {
    let w = world();
    std::fs::write(
        picked(&w),
        manifest_text(&w.program, "claude-opus-5-5").replace("\"Scout\"", "\"claude\""),
    )
    .expect("manifest");
    let err = w
        .manifests
        .preview(&picked(&w), &builtins())
        .expect_err("taken");
    assert!(err.contains("Claude"), "{err}");
}

#[test]
fn tp_man_07_an_icon_that_isn_t_a_png_or_leaves_the_folder_is_left_out() {
    let w = world();
    std::fs::write(w.from.join("scout.png"), b"<svg onload=alert(1)>").expect("not a png");
    let p = preview(&w);
    assert!(!p.has_icon);
    assert!(p.notes.iter().any(|n| n.contains("icon")), "{:?}", p.notes);

    let w = world();
    let outside = w.scratch.0.join("elsewhere.png");
    std::fs::write(&outside, PNG).expect("outside");
    std::fs::remove_file(w.from.join("scout.png")).expect("removed");
    std::os::unix::fs::symlink(&outside, w.from.join("scout.png")).expect("link out");
    let p = preview(&w);
    assert!(!p.has_icon, "a link out of the folder isn't followed");
}

#[test]
fn tp_man_07_secrets_already_in_the_keychain_aren_t_listed_as_missing() {
    let w = world();
    w.secrets
        .set_mcp(
            "notes-mcp",
            &Secret::new("notes-token-Rk2").expect("secret"),
        ) // gitleaks:allow
        .expect("kept");
    assert!(preview(&w).missing_secrets.is_empty());
}

#[test]
fn tp_man_07_only_a_small_regular_file_is_read() {
    let w = world();
    assert!(
        w.manifests.preview(&w.from, &builtins()).is_err(),
        "a folder"
    );
    let big = w.from.join("big.corral-agent.toml");
    std::fs::write(&big, vec![b'#'; 70 * 1024]).expect("big");
    assert!(w.manifests.preview(&big, &builtins()).is_err(), "too big");
    assert!(
        w.manifests
            .preview(&w.from.join("missing.toml"), &builtins())
            .is_err()
    );
}

#[test]
fn tp_man_07_an_imported_agent_can_be_removed() {
    let w = world();
    let p = preview(&w);
    w.manifests.import(&p.ticket).expect("imported");
    w.manifests.remove("custom-scout").expect("removed");
    assert!(w.manifests.list().expect("list").is_empty());
    assert!(
        w.manifests.remove("custom-scout").is_err(),
        "nothing to remove"
    );
    assert!(
        w.manifests.remove("../grok").is_err(),
        "only a custom agent's ID"
    );
}
