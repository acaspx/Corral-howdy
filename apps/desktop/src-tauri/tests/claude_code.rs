//! Adding Claude Code (M5; ADR-017, TP-ACP-16, TP-MAN-04). The user adds the adapter they
//! installed; Corral keeps its path and the SHA-256 of the file it resolves to, written whole in
//! its own folder, and runs only that file. A setup that can't be read means nothing is added.
//! Claude Code joins the corral only while the Anthropic key is connected, and works in its own
//! folder, `~/Corral/Claude Code`, with a config folder of Corral's.

use corral_adapters::acp::sha256_file;
use corral_adapters::catalog::CliAgent;
use corral_adapters::linked::LinkedSettings;
use corral_desktop_lib::agent_names::AgentNames;
use corral_desktop_lib::agent_policies::AgentPolicies;
use corral_desktop_lib::claude_code::{
    ADAPTER, ClaudeCodeRuns, ClaudeCodeSetup, GAPS, INSTALL, bin_dir, found_in, launch, status,
};
use corral_desktop_lib::corral_state::corral_with;
use corral_secrets::MemoryStore;
use corral_secrets::Provider;
use corral_tools::CheckpointDesk;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corral-claude-code-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clear scratch");
    }
    std::fs::create_dir_all(&dir).expect("scratch");
    std::fs::canonicalize(&dir).expect("canonical")
}

/// An installed adapter as npm leaves it: a `bin` link to the package's entry file.
fn installed(dir: &Path) -> PathBuf {
    let package = dir.join("lib/node_modules/@agentclientprotocol/claude-agent-acp/dist");
    std::fs::create_dir_all(&package).expect("package");
    let entry = package.join("index.js");
    std::fs::write(&entry, "#!/usr/bin/env node\nconsole.log('hi')\n").expect("entry");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let link = bin.join(ADAPTER);
    std::os::unix::fs::symlink(&entry, &link).expect("link");
    link
}

#[test]
fn tp_man_04_adding_it_keeps_its_path_and_the_hash_of_the_file_it_runs() {
    let dir = scratch();
    let link = installed(&dir);
    let setup = ClaudeCodeSetup::open(dir.join("claude-code.json"));
    assert_eq!(setup.added(), None);
    let added = setup.add(&link).expect("added");
    assert_eq!(
        added.program, link,
        "the path as installed, so its folder is on PATH"
    );
    let entry = std::fs::canonicalize(&link).expect("entry");
    assert_eq!(added.sha256, sha256_file(&entry).expect("hash"));
    assert_eq!(setup.added(), Some(added.clone()));
    // Read back after a relaunch.
    let again = ClaudeCodeSetup::open(dir.join("claude-code.json"));
    assert_eq!(again.problem(), None);
    assert_eq!(again.added(), Some(added));
}

#[test]
fn tp_man_04_only_a_file_can_be_added() {
    let dir = scratch();
    let setup = ClaudeCodeSetup::open(dir.join("claude-code.json"));
    assert!(setup.add(&dir.join("missing")).is_err(), "a missing file");
    assert!(setup.add(&dir).is_err(), "a folder");
    assert!(
        setup.add(Path::new("relative/claude-agent-acp")).is_err(),
        "a relative path"
    );
    assert_eq!(setup.added(), None);
    assert!(!dir.join("claude-code.json").exists(), "nothing was saved");
}

#[test]
fn tp_acp_16_removing_it_forgets_it() {
    let dir = scratch();
    let link = installed(&dir);
    let setup = ClaudeCodeSetup::open(dir.join("claude-code.json"));
    setup.add(&link).expect("added");
    setup.remove().expect("removed");
    assert_eq!(setup.added(), None);
    assert_eq!(
        ClaudeCodeSetup::open(dir.join("claude-code.json")).added(),
        None
    );
}

#[test]
fn tp_acp_16_a_setup_that_cant_be_read_means_nothing_added() {
    let dir = scratch();
    std::fs::write(dir.join("claude-code.json"), "{ not json").expect("broken");
    let setup = ClaudeCodeSetup::open(dir.join("claude-code.json"));
    assert_eq!(setup.added(), None);
    assert!(setup.problem().is_some());
}

#[test]
fn tp_acp_16_corral_finds_the_adapter_where_npm_puts_it() {
    let one = scratch();
    let two = scratch();
    let link = installed(&two);
    let found = found_in(&[one.join("bin"), two.join("bin"), two.join("bin")]);
    assert_eq!(found, [link], "once, from the folder that has it");
}

#[test]
fn tp_acp_16_it_runs_in_its_own_folder_with_a_config_folder_of_corrals() {
    let dir = scratch();
    let link = installed(&dir);
    let setup = ClaudeCodeSetup::open(dir.join("claude-code.json"));
    let added = setup.add(&link).expect("added");
    let home = Path::new("/Users/me");
    let data = Path::new("/Users/me/Library/Application Support/corral");
    let launch = launch(&added, home, data);
    assert_eq!(launch.program, link);
    assert_eq!(launch.sha256, added.sha256);
    assert_eq!(launch.cwd, home.join("Corral").join("Claude Code"));
    assert_eq!(launch.config_dir, data.join("claude-code").join("config"));
    assert_eq!(bin_dir(&added), Some(dir.join("bin")));
}

#[test]
fn tp_acp_16_its_status_says_how_to_install_it_and_what_corral_cant_see() {
    let dir = scratch();
    let link = installed(&dir);
    let setup = ClaudeCodeSetup::open(dir.join("claude-code.json"));
    let before = status(&setup, std::slice::from_ref(&link), false);
    assert_eq!(before.added, None);
    assert_eq!(before.found, [link.to_string_lossy().into_owned()]);
    assert!(!before.key_connected);
    assert_eq!(before.install, INSTALL);
    assert!(INSTALL.contains("@agentclientprotocol/claude-agent-acp"));
    assert_eq!(before.gaps, GAPS.map(str::to_owned));
    assert!(GAPS.iter().any(|g| g.contains("reads")), "{GAPS:?}");
    setup.add(&link).expect("added");
    let after = status(&setup, &[], true);
    let added = after.added.expect("added");
    assert_eq!(added.program, link.to_string_lossy());
    assert_eq!(added.sha256.len(), 64);
    assert!(after.key_connected);
}

#[test]
fn tp_acp_16_claude_code_joins_the_corral_when_added_with_the_anthropic_key() {
    let names = AgentNames::default();
    let none = LinkedSettings::default();
    let both = corral_with(
        &[Provider::Anthropic],
        &none,
        &names,
        &[CliAgent::ClaudeCode],
    );
    assert_eq!(
        both.cards
            .iter()
            .map(|c| c.id.to_string())
            .collect::<Vec<_>>(),
        ["claude", "claude-code"]
    );
    assert_eq!(
        both.runnable
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["claude", "claude-code"]
    );
    let no_key = corral_with(&[Provider::Xai], &none, &names, &[CliAgent::ClaudeCode]);
    let claude_code = CliAgent::ClaudeCode.agent_card().id;
    assert!(no_key.cards.iter().all(|c| c.id != claude_code));
    assert!(!no_key.runnable.contains(&claude_code));
}

fn runs(dir: &Path, setup: Arc<ClaudeCodeSetup>) -> ClaudeCodeRuns {
    ClaudeCodeRuns::new(
        setup,
        Arc::new(MemoryStore::default()),
        AgentPolicies::new(dir.join("policies")),
        Arc::new(CheckpointDesk::default()),
        dir.join("home"),
        dir.join("data"),
    )
}

#[test]
fn tp_acp_16_a_task_for_claude_code_before_its_added_says_to_add_it() {
    let dir = scratch();
    let setup = Arc::new(ClaudeCodeSetup::open(dir.join("claude-code.json")));
    let Err(message) = runs(&dir, setup).driver() else {
        panic!("no driver without an adapter");
    };
    assert!(message.contains("Add it in Settings"), "{message}");
}

#[test]
fn tp_acp_16_each_run_gets_its_folder_ready() {
    let dir = scratch();
    let link = installed(&dir);
    let setup = Arc::new(ClaudeCodeSetup::open(dir.join("claude-code.json")));
    setup.add(&link).expect("added");
    assert!(runs(&dir, Arc::clone(&setup)).driver().is_ok());
    assert!(
        dir.join("home/Corral/Claude Code").is_dir(),
        "it starts in its folder, so the folder is made first"
    );
}
