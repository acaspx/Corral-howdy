//! A rename can't take an imported agent's name (TP-AED-09). Two agents with one name would
//! share `~/Corral/<name>`, and an imported agent's folder may not be there yet (it's made on
//! its first task), so the folder check alone doesn't catch it.

use corral_desktop_lib::agent_editor::{AgentEdit, AgentEditor};
use corral_desktop_lib::agent_names::AgentNames;
use corral_desktop_lib::agent_settings::AgentSettings;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-editor-imported-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("clear");
        }
        std::fs::create_dir_all(path.join("data/agents")).expect("data");
        std::fs::create_dir_all(path.join("home/Corral")).expect("home");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover temp folder only costs disk space.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rename(name: &str) -> AgentEdit {
    AgentEdit {
        name: Some(name.into()),
        model: None,
        monthly_cap_micro_usd: None,
    }
}

#[test]
fn tp_aed_09_a_rename_can_t_take_an_imported_agent_s_name() {
    let s = Scratch::new();
    let names = AgentNames::default();
    let editor = AgentEditor::open(
        AgentSettings::new(s.0.join("data/agents")),
        names.clone(),
        Some(s.0.join("home")),
    )
    .with_imported(Arc::new(|| Ok(vec!["Scout".to_owned()])));
    let error = editor.save("grok", rename("scout")).expect_err("taken");
    assert!(error.contains("Scout"), "{error}");
    assert!(error.contains("imported"), "{error}");
    assert_eq!(names.name_of(&"grok".into()), "Grok", "nothing changed");
    assert!(
        !s.0.join("data/agents/grok.toml").exists(),
        "nothing written"
    );
    editor
        .save("grok", rename("Ada"))
        .expect("another name is fine");
}

#[test]
fn tp_aed_09_imported_names_that_can_t_be_read_refuse_every_rename() {
    let s = Scratch::new();
    let editor = AgentEditor::open(
        AgentSettings::new(s.0.join("data/agents")),
        AgentNames::default(),
        Some(s.0.join("home")),
    )
    .with_imported(Arc::new(|| Err("custom-scout can't be used".to_owned())));
    let error = editor.save("grok", rename("Ada")).expect_err("fail closed");
    assert!(error.contains("can't be used"), "{error}");
    // Going back to its catalog name needs no check.
    editor
        .save(
            "grok",
            AgentEdit {
                name: None,
                model: None,
                monthly_cap_micro_usd: None,
            },
        )
        .expect("back to Grok");
}
