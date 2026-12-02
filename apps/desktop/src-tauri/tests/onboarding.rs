//! TP-ONB-01..06: onboarding, the first agent in under 3 minutes (M8 item 4; decided
//! 2026-12-02). Until it's done, the window shows a welcome flow instead of the settings page:
//! pick an agent, connect it, give it a first task. The core keeps whether it's done in
//! `onboarding.json`, lists the corral's agents for the last step, and sends that one first task
//! through the same controls as a drop's card, once.

use corral_desktop_lib::onboarding::{
    FirstAgent, FirstRun, MAX_ONBOARDING_BYTES, Onboarding, OnboardingStatus, key_page,
};
use corral_secrets::Provider;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "corral-onboarding-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir); // A leftover from an earlier run, if any.
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

/// A corral with these agents and these runs; it records each deploy.
#[derive(Default)]
struct Corral {
    agents: Vec<FirstAgent>,
    ran: bool,
    refuse: Option<String>,
    deployed: Mutex<Vec<(String, String)>>,
}

impl FirstRun for Corral {
    fn agents(&self) -> Vec<FirstAgent> {
        self.agents.clone()
    }

    fn has_runs(&self) -> Result<bool, String> {
        Ok(self.ran)
    }

    fn deploy(&self, agent: &str, prompt: &str) -> Result<(), String> {
        if let Some(why) = &self.refuse {
            return Err(why.clone());
        }
        self.deployed
            .lock()
            .expect("lock")
            .push((agent.to_owned(), prompt.to_owned()));
        Ok(())
    }
}

fn grok() -> FirstAgent {
    FirstAgent {
        agent: "grok".into(),
        name: "Grok".into(),
    }
}

fn with(corral: Corral) -> (Onboarding, Arc<Corral>, PathBuf) {
    let path = scratch().join("onboarding.json");
    let onboarding = Onboarding::open(&path);
    let corral = Arc::new(corral);
    onboarding.attach(Arc::clone(&corral) as Arc<dyn FirstRun>);
    (onboarding, corral, path)
}

#[test]
fn tp_onb_01_a_first_launch_isn_t_onboarded_and_has_no_agents_yet() {
    let onboarding = Onboarding::open(scratch().join("onboarding.json"));
    assert_eq!(
        onboarding.status(),
        Ok(OnboardingStatus {
            done: false,
            agents: Vec::new(),
        }),
        "before the corral opens"
    );
    let (onboarding, _, _) = with(Corral::default());
    assert_eq!(
        onboarding.status(),
        Ok(OnboardingStatus {
            done: false,
            agents: Vec::new(),
        })
    );
}

#[test]
fn tp_onb_02_the_corral_s_agents_are_listed_once_one_connects() {
    let (onboarding, _, _) = with(Corral {
        agents: vec![grok()],
        ..Corral::default()
    });
    assert_eq!(onboarding.status().expect("status").agents, vec![grok()]);
}

#[test]
fn tp_onb_03_skipping_finishes_it_for_good() {
    let (onboarding, _, path) = with(Corral::default());
    assert!(onboarding.finish().expect("finish").done);
    assert_eq!(
        std::fs::read_to_string(&path).expect("saved"),
        r#"{"done":true}"#
    );
    let again = Onboarding::open(&path);
    assert!(again.status().expect("status").done, "kept across launches");
}

#[test]
fn tp_onb_03_someone_who_has_run_a_task_is_already_onboarded() {
    let (onboarding, _, _) = with(Corral {
        agents: vec![grok()],
        ran: true,
        ..Corral::default()
    });
    assert!(onboarding.status().expect("status").done);
}

#[test]
fn tp_onb_04_the_first_task_goes_to_the_agent_and_finishes_onboarding() {
    let (onboarding, corral, path) = with(Corral {
        agents: vec![grok()],
        ..Corral::default()
    });
    let status = onboarding
        .first_task("grok", "Tell me what you can do in Corral, in three lines.")
        .expect("sent");
    assert!(status.done);
    assert_eq!(
        *corral.deployed.lock().expect("lock"),
        [(
            "grok".to_owned(),
            "Tell me what you can do in Corral, in three lines.".to_owned()
        )]
    );
    assert!(path.exists());
    let again = onboarding.first_task("grok", "Another one");
    assert!(again.is_err(), "only once: later tasks go from the corral");
    assert_eq!(corral.deployed.lock().expect("lock").len(), 1);
}

#[test]
fn tp_onb_04_a_first_task_is_refused_for_an_agent_not_in_the_corral() {
    let (onboarding, corral, path) = with(Corral {
        agents: vec![grok()],
        ..Corral::default()
    });
    let err = onboarding
        .first_task("claude", "Hello")
        .expect_err("not in the corral");
    assert!(err.contains("claude"), "{err}");
    assert!(corral.deployed.lock().expect("lock").is_empty());
    assert!(!path.exists());
}

#[test]
fn tp_onb_04_a_refused_deploy_leaves_onboarding_open() {
    let (onboarding, _, path) = with(Corral {
        agents: vec![grok()],
        refuse: Some("Grok's key was refused".into()),
        ..Corral::default()
    });
    let err = onboarding.first_task("grok", "Hello").expect_err("refused");
    assert_eq!(err, "Grok's key was refused");
    assert!(!onboarding.status().expect("status").done);
    assert!(!path.exists());
}

#[test]
fn tp_onb_04_no_first_task_before_the_corral_opens() {
    let onboarding = Onboarding::open(scratch().join("onboarding.json"));
    assert!(onboarding.first_task("grok", "Hello").is_err());
}

#[test]
fn tp_onb_05_a_damaged_or_huge_file_is_an_error_not_a_guess() {
    let (onboarding, _, path) = with(Corral::default());
    std::fs::write(&path, b"{\"done\": \"yes\"}").expect("write");
    assert!(onboarding.status().is_err());
    std::fs::write(&path, vec![b' '; MAX_ONBOARDING_BYTES + 1]).expect("write");
    assert!(onboarding.status().is_err());
}

#[test]
fn tp_onb_06_each_provider_s_key_page_is_a_fixed_https_url_on_its_own_site() {
    assert_eq!(key_page(Provider::Xai), "https://console.x.ai/");
    assert_eq!(
        key_page(Provider::Anthropic),
        "https://platform.claude.com/settings/keys"
    );
    assert_eq!(
        key_page(Provider::OpenAi),
        "https://platform.openai.com/api-keys"
    );
    assert_eq!(key_page(Provider::Meta), "https://dev.meta.ai/");
}
