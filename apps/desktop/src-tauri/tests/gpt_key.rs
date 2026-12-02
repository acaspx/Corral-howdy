//! GPT on an OpenAI API key (M5 item 3; TP-GPTKEY-03, 04). While a ChatGPT plan is signed in,
//! GPT uses it; without one, GPT runs on the OpenAI key at the priced models' rates, under its
//! monthly cap. Its settings keep a model for each: the plan's (`model`, a slug) and the key's
//! (`key_model`, one of the priced table's), so switching between them loses neither.

use corral_adapters::catalog::GPT_MODEL;
use corral_adapters::catalog::model_choice;
use corral_adapters::chatgpt::PlanModel;
use corral_core::budget::{LedgerConfig, LocalMonths, SpendLedger};
use corral_core::clock::ManualClock;
use corral_core::ids::AgentId;
use corral_desktop_lib::agent_editor::{AgentEdit, AgentEditor, PlanModels, PlanState};
use corral_desktop_lib::agent_names::AgentNames;
use corral_desktop_lib::agent_settings::{AgentSettings, AgentSetup};
use corral_secrets::Provider;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "corral-gpt-key-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("clear");
        }
        std::fs::create_dir_all(path.join("agents")).expect("agents");
        std::fs::create_dir_all(path.join("home/Corral")).expect("home");
        Self(path)
    }

    fn settings(&self) -> AgentSettings {
        AgentSettings::new(self.0.join("agents"))
    }

    fn write(&self, text: &str) {
        std::fs::write(self.0.join("agents/gpt.toml"), text).expect("write");
    }

    fn read(&self) -> String {
        std::fs::read_to_string(self.0.join("agents/gpt.toml")).expect("read")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover temp folder only costs disk space.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn gpt() -> AgentId {
    AgentId::from("gpt")
}

fn plan() -> PlanModels {
    PlanModels::Listed(vec![PlanModel {
        slug: "gpt-alpha".into(),
        display_name: "GPT Alpha".into(),
    }])
}

fn edit(model: Option<&str>, cap: Option<u64>) -> AgentEdit {
    AgentEdit {
        name: None,
        model: model.map(str::to_owned),
        monthly_cap_micro_usd: cap,
    }
}

// ---- TP-GPTKEY-03: the settings ---------------------------------------------------------------

#[test]
fn tp_gptkey_03_gpt_s_key_model_defaults_and_is_kept_beside_its_plan_model() {
    let s = Scratch::new();
    let settings = s.settings();
    assert_eq!(
        settings.load(&gpt()).expect("defaults").model.map(|m| m.id),
        Some(GPT_MODEL)
    );
    s.write("model = \"gpt-alpha\"\nkey_model = \"gpt-6-luna\"\n");
    assert_eq!(
        settings.load(&gpt()).expect("usable").model.map(|m| m.id),
        Some("gpt-6-luna"),
        "the key's model"
    );
    assert_eq!(
        settings.plan_model(&gpt()).expect("usable").as_deref(),
        Some("gpt-alpha"),
        "the plan's model"
    );
    // Saving either keeps the other.
    let luna = model_choice(Provider::OpenAi, "gpt-6.2-astra");
    let setup = AgentSetup {
        model: luna,
        monthly_cap_micro_usd: Some(3_000_000),
    };
    settings.save_all(&gpt(), &setup, None).expect("saved");
    assert_eq!(
        settings.plan_model(&gpt()).expect("usable").as_deref(),
        Some("gpt-alpha")
    );
    settings
        .save_all_on_plan(&gpt(), &setup, Some("gpt-beta"), None)
        .expect("saved");
    assert_eq!(
        settings.load(&gpt()).expect("usable").model.map(|m| m.id),
        Some("gpt-6.2-astra")
    );
    assert_eq!(
        settings.load(&gpt()).expect("usable").monthly_cap_micro_usd,
        Some(3_000_000)
    );
    // A cap-only save keeps both.
    settings
        .save(
            &gpt(),
            &AgentSetup {
                model: None,
                monthly_cap_micro_usd: Some(1_000_000),
            },
        )
        .expect("saved");
    let text = s.read();
    assert!(
        text.contains("gpt-beta") && text.contains("gpt-6.2-astra"),
        "{text}"
    );
}

#[test]
fn tp_gptkey_03_a_key_model_that_isn_t_priced_or_on_the_wrong_agent_can_t_be_used() {
    let s = Scratch::new();
    s.write("key_model = \"gpt-retired\"\n");
    let why = s.settings().load(&gpt()).expect_err("unpriced");
    assert!(why.contains("gpt.toml"), "{why}");
    std::fs::write(
        s.0.join("agents/claude.toml"),
        "key_model = \"gpt-6-luna\"\n",
    )
    .expect("write");
    let why = s
        .settings()
        .load(&AgentId::from("claude"))
        .expect_err("only an agent that can run on a plan has a key model");
    assert!(why.contains("claude.toml"), "{why}");
}

// ---- TP-GPTKEY-04: the editor -----------------------------------------------------------------

fn editor(s: &Scratch) -> (AgentEditor, Arc<SpendLedger>) {
    let editor = AgentEditor::open(s.settings(), AgentNames::default(), Some(s.0.join("home")));
    let ledger = Arc::new(SpendLedger::new(
        LedgerConfig::default(),
        LocalMonths::fixed(0).expect("utc"),
    ));
    editor.attach(Arc::clone(&ledger), Arc::new(ManualClock::at(1_000)));
    (editor, ledger)
}

#[test]
fn tp_gptkey_04_without_a_plan_gpt_shows_its_priced_models_and_a_cap() {
    let s = Scratch::new();
    let (editor, _) = editor(&s);
    let views = editor.views_on_plan(&PlanModels::SignedOut);
    let view = views.iter().find(|v| v.agent == "gpt").expect("gpt");
    assert_eq!(view.chatgpt_plan, None, "on the key: prices and a cap");
    let ids: Vec<&str> = view.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "gpt-6.2-sol",
            "gpt-6.2-astra",
            "gpt-6.1-terra",
            "gpt-6-luna"
        ]
    );
    assert_eq!(
        view.models[0].price,
        "$2.00 in and $10.00 out per million tokens; $4.00 and $15.00 from 272,001 prompt tokens"
    );
    assert_eq!(view.model.as_deref(), Some(GPT_MODEL));
    assert!(view.spent_micro_usd.is_some());

    // Signed in, the plan's models as before.
    let on_plan = editor.views_on_plan(&plan());
    let view = on_plan.iter().find(|v| v.agent == "gpt").expect("gpt");
    assert_eq!(view.chatgpt_plan, Some(PlanState::SignedIn));
    assert_eq!(view.model.as_deref(), Some("gpt-alpha"));
}

#[test]
fn tp_gptkey_04_without_a_plan_a_save_keeps_a_key_model_and_its_cap() {
    let s = Scratch::new();
    let (editor, ledger) = editor(&s);
    let saved = editor
        .save_on_plan(
            "gpt",
            edit(Some("gpt-6-luna"), Some(4_000_000)),
            &PlanModels::SignedOut,
        )
        .expect("a priced model");
    assert_eq!(saved.model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(ledger.agent_cap(&gpt()), 4_000_000);
    let error = editor
        .save_on_plan("gpt", edit(Some("gpt-alpha"), None), &PlanModels::SignedOut)
        .expect_err("a plan slug isn't a key model");
    assert!(
        error.contains("isn't a model Corral offers for GPT"),
        "{error}"
    );
    // The plan's model saved later leaves the key's alone.
    editor
        .save_on_plan("gpt", edit(Some("gpt-alpha"), Some(4_000_000)), &plan())
        .expect("a listed model");
    assert_eq!(
        s.settings()
            .load(&gpt())
            .expect("usable")
            .model
            .map(|m| m.id),
        Some("gpt-6-luna")
    );
}
