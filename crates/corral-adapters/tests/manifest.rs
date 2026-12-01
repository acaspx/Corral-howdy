//! Custom agent manifests, `corral-agent.toml` (M5 item 5; docs/01 §4; security model T7, T23,
//! T29; TP-MAN-01, 05, 06, TP-LOGO-02). A manifest is untrusted: read with a strict schema
//! (unknown keys are errors), every field bounded and checked, its profile held to the global
//! ceilings, its folders inside `~/Corral`, its MCP servers' secrets Keychain references only.
//! What it would let the agent do is summed up, against the defaults or the agent it replaces,
//! before anything is added.

use corral_adapters::manifest::{Change, Item, MAX_MANIFEST, Manifest, ManifestError};
use corral_core::domain::ActionClass;
use corral_policy::Rule;
use corral_secrets::Provider;

const SCOUT: &str = r#"
name        = "Scout"
adapter     = "native"
provider    = "anthropic"
model       = "claude-sonnet-4-5"
persona     = "You research topics and return cited summaries."
icon        = "scout.png"
provider_tools = ["web_search"]

[[mcp_servers]]
name    = "notes"
command = "/usr/local/bin/notes-mcp"
args    = ["--stdio"]
secrets = { NOTES_TOKEN = "keychain:notes-mcp" }

[policy]
profile = "researcher"

[profiles.researcher]
sandbox_roots = ["~/Corral/Scout"]
net_allow     = ["*.wikipedia.org", "arxiv.org"]
rules = [
  { class = "write.local",    decision = "allow" },
  { class = "net.write",      decision = "deny"  },
  { class = "provider_tools", decision = "allow" },
]
mcp_tools   = [{ tool = "notes/search", decision = "allow" }]
mcp_trusted = ["notes"]

[budget]
per_run_usd = 0.50
monthly_usd = 20.00
"#;

fn scout() -> Manifest {
    Manifest::from_toml(SCOUT).expect("Scout's manifest")
}

/// Scout's manifest with `from` replaced by `to`, once.
fn changed(from: &str, to: &str) -> String {
    assert_eq!(SCOUT.matches(from).count(), 1, "{from}");
    SCOUT.replace(from, to)
}

fn refused(text: &str) -> ManifestError {
    Manifest::from_toml(text).expect_err("refused")
}

// ---- TP-MAN-01: the schema ----------------------------------------------------------------

#[test]
fn tp_man_01_a_manifest_is_read_whole() {
    let m = scout();
    assert_eq!(m.name.as_str(), "Scout");
    assert_eq!(m.provider, Provider::Anthropic);
    assert_eq!(m.model, "claude-sonnet-4-5");
    assert_eq!(m.persona, "You research topics and return cited summaries.");
    assert_eq!(m.icon.as_deref(), Some(std::path::Path::new("scout.png")));
    assert_eq!(m.provider_tools, ["web_search"]);
    assert_eq!(m.mcp_servers.len(), 1);
    assert_eq!(m.mcp_servers[0].name, "notes");
    assert_eq!(m.mcp_servers[0].args, ["--stdio"]);
    assert_eq!(m.mcp_servers[0].secrets["NOTES_TOKEN"], "notes-mcp");
    assert_eq!(
        m.policy.effective(ActionClass::WriteLocal).rule,
        Rule::Allow
    );
    assert_eq!(m.policy.effective(ActionClass::NetWrite).rule, Rule::Deny);
    assert_eq!(m.per_run_micro_usd, Some(500_000));
    assert_eq!(m.monthly_micro_usd, Some(20_000_000));
}

#[test]
fn tp_man_01_the_least_a_manifest_needs() {
    let m = Manifest::from_toml(
        "name = \"Plain\"\nadapter = \"native\"\nprovider = \"xai\"\nmodel = \"grok-4\"\n",
    )
    .expect("a plain agent");
    assert_eq!(m.persona, "");
    assert!(m.icon.is_none() && m.provider_tools.is_empty() && m.mcp_servers.is_empty());
    assert_eq!(
        m.policy.effective(ActionClass::WriteLocal).rule,
        Rule::Ask,
        "no profile is the defaults"
    );
    assert_eq!((m.per_run_micro_usd, m.monthly_micro_usd), (None, None));
}

#[test]
fn tp_man_01_unknown_keys_anywhere_are_refused() {
    for (from, to) in [
        (
            "name        = \"Scout\"",
            "name = \"Scout\"\nauto_approve = true",
        ),
        (
            "args    = [\"--stdio\"]",
            "args = [\"--stdio\"]\nenv = { PATH = \"/tmp\" }",
        ),
        (
            "profile = \"researcher\"",
            "profile = \"researcher\"\nceilings = \"none\"",
        ),
        (
            "mcp_trusted = [\"notes\"]",
            "mcp_trusted = [\"notes\"]\nskip_checkpoints = true",
        ),
        (
            "monthly_usd = 20.00",
            "monthly_usd = 20.00\nunlimited = true",
        ),
    ] {
        let err = refused(&changed(from, to));
        assert!(
            matches!(err, ManifestError::Parse(_) | ManifestError::Profile(_)),
            "{to}: {err:?}"
        );
    }
}

#[test]
fn tp_man_01_each_field_is_checked() {
    for (from, to, what) in [
        (
            "name        = \"Scout\"",
            "name = \"../Scout\"",
            "a name that's a path",
        ),
        ("name        = \"Scout\"", "name = \"\"", "an empty name"),
        (
            "adapter     = \"native\"",
            "adapter = \"acp\"",
            "an adapter manifests can't use yet",
        ),
        (
            "provider    = \"anthropic\"",
            "provider = \"acme\"",
            "an unknown provider",
        ),
        (
            "model       = \"claude-sonnet-4-5\"",
            "model = \"claude sonnet\"",
            "a model with a space",
        ),
        (
            "model       = \"claude-sonnet-4-5\"",
            "model = \"\"",
            "no model",
        ),
        (
            "provider_tools = [\"web_search\"]",
            "provider_tools = [\"code_execution\"]",
            "a tool the provider doesn't offer Corral",
        ),
        (
            "provider_tools = [\"web_search\"]",
            "provider_tools = [\"web_search\", \"web_search\"]",
            "a tool twice",
        ),
        (
            "profile = \"researcher\"",
            "profile = \"writer\"",
            "a profile it doesn't define",
        ),
        ("per_run_usd = 0.50", "per_run_usd = -1.0", "a negative cap"),
        (
            "per_run_usd = 0.50",
            "per_run_usd = 1e12",
            "a cap past any real one",
        ),
        (
            "monthly_usd = 20.00",
            "monthly_usd = 0.10",
            "a monthly cap under the per-run cap",
        ),
    ] {
        let err = refused(&changed(from, to));
        assert!(!err.to_string().is_empty(), "{what}");
    }
    let long = format!("persona = \"{}\"", "a".repeat(8_001));
    assert!(matches!(
        refused(&changed(
            "persona     = \"You research topics and return cited summaries.\"",
            &long
        )),
        ManifestError::TooLong(_)
    ));
    let huge = format!("{SCOUT}\n# {}", "x".repeat(MAX_MANIFEST));
    assert!(matches!(refused(&huge), ManifestError::TooBig));
}

#[test]
fn tp_man_01_provider_tools_need_the_profile_to_allow_them() {
    let err = refused(&changed(
        "  { class = \"provider_tools\", decision = \"allow\" },\n",
        "",
    ));
    assert!(
        matches!(err, ManifestError::ProviderToolsNotAllowed),
        "{err:?}"
    );
}

#[test]
fn tp_man_01_extra_profiles_are_refused() {
    let err = refused(&format!("{SCOUT}\n[profiles.spare]\nloop_limit = 3\n"));
    assert!(err.to_string().contains("spare"), "{err}");
}

// ---- T7: the profile stays under the ceilings and inside ~/Corral -------------------------

#[test]
fn tp_man_01_a_profile_can_t_widen_past_the_ceilings() {
    for rule in [
        "{ class = \"money.spend\", decision = \"allow\" }",
        "{ class = \"exec.shell\",  decision = \"allow\" }",
        "{ class = \"delete.local\", decision = \"allow\" }",
        "{ class = \"unknown\",     decision = \"ask\" }",
    ] {
        let err = refused(&changed(
            "  { class = \"net.write\",      decision = \"deny\"  },",
            &format!("  {rule},"),
        ));
        assert!(matches!(err, ManifestError::Profile(_)), "{rule}: {err:?}");
    }
}

#[test]
fn tp_man_01_folders_stay_inside_corral() {
    for root in [
        "~",
        "~/Documents",
        "/",
        "~/Corral/../.ssh",
        "~/Corral",
        "/Users/a/Corral/x",
    ] {
        let err = refused(&changed(
            "sandbox_roots = [\"~/Corral/Scout\"]",
            &format!("sandbox_roots = [\"{root}\"]"),
        ));
        assert!(matches!(err, ManifestError::Folder(_)), "{root}: {err:?}");
    }
    Manifest::from_toml(&changed(
        "sandbox_roots = [\"~/Corral/Scout\"]",
        "sandbox_roots = [\"~/Corral/Scout\", \"~/Corral/Shared notes\"]",
    ))
    .expect("folders in ~/Corral");
}

// ---- TP-LOGO-02: the icon stays in the manifest's folder ----------------------------------

#[test]
fn tp_logo_02_an_icon_that_leaves_the_manifest_s_folder_is_refused() {
    for icon in [
        "../scout.png",
        "/etc/scout.png",
        "a/../../scout.png",
        "scout.exe",
        "~/scout.png",
        "",
    ] {
        let err = refused(&changed(
            "icon        = \"scout.png\"",
            &format!("icon = \"{icon}\""),
        ));
        assert!(matches!(err, ManifestError::Icon(_)), "{icon}: {err:?}");
    }
    let m = Manifest::from_toml(&changed(
        "icon        = \"scout.png\"",
        "icon = \"art/Scout.SVG\"",
    ))
    .expect("a picture in a subfolder");
    assert_eq!(
        m.icon.as_deref(),
        Some(std::path::Path::new("art/Scout.SVG"))
    );
}

// ---- TP-MAN-05: MCP servers' secrets are Keychain references ------------------------------

#[test]
fn tp_man_05_a_literal_secret_is_refused_without_repeating_it() {
    let secret = "sk-notes-Qm8Lk2Xw"; // gitleaks:allow (made-up)
    let err = refused(&changed("\"keychain:notes-mcp\"", &format!("\"{secret}\"")));
    assert!(matches!(err, ManifestError::McpServer(_)), "{err:?}");
    assert!(!err.to_string().contains(secret), "{err}");
}

#[test]
fn tp_man_05_an_mcp_server_is_checked_like_the_settings_check_one() {
    for (from, to) in [
        (
            "command = \"/usr/local/bin/notes-mcp\"",
            "command = \"notes-mcp\"",
        ),
        ("name    = \"notes\"", "name = \"Notes!\""),
        ("NOTES_TOKEN = ", "PATH = "),
    ] {
        let err = refused(&changed(from, to));
        assert!(matches!(err, ManifestError::McpServer(_)), "{to}: {err:?}");
    }
    let twice = changed(
        "[policy]",
        "[[mcp_servers]]\nname = \"notes\"\ncommand = \"/usr/local/bin/other\"\n\n[policy]",
    );
    assert!(matches!(refused(&twice), ManifestError::McpServer(_)));
}

// ---- TP-MAN-06: what it would let the agent do --------------------------------------------

fn find<'a>(items: &'a [Item], text: &str) -> &'a Item {
    items
        .iter()
        .find(|item| item.text.contains(text))
        .unwrap_or_else(|| panic!("no item {text:?} in {items:#?}"))
}

#[test]
fn tp_man_06_a_new_agent_is_summed_up_against_the_defaults() {
    let summary = scout().summary(None);
    let items = &summary.items;
    assert_eq!(find(items, "Anthropic").change, Change::Added);
    assert_eq!(find(items, "claude-sonnet-4-5").change, Change::Added);
    assert_eq!(find(items, "write.local").change, Change::Wider);
    assert_eq!(find(items, "net.write").change, Change::Narrower);
    assert_eq!(find(items, "provider_tools").change, Change::Wider);
    assert_eq!(find(items, "web_search").change, Change::Added);
    assert_eq!(find(items, "~/Corral/Scout").change, Change::Added);
    assert_eq!(find(items, "arxiv.org").change, Change::Added);
    let notes = find(items, "/usr/local/bin/notes-mcp");
    assert_eq!(notes.change, Change::Added);
    assert!(notes.text.contains("NOTES_TOKEN"), "{}", notes.text);
    assert_eq!(find(items, "notes/search").change, Change::Wider);
    assert_eq!(find(items, "trusts notes").change, Change::Wider);
    assert_eq!(find(items, "$0.50").change, Change::Added);
    assert!(
        items.iter().all(|i| !i.text.contains("read.local:")),
        "classes left at their defaults aren't listed"
    );
    assert!(summary.widens(), "it asks for more than the defaults");
}

#[test]
fn tp_man_06_an_update_is_summed_up_against_the_agent_it_replaces() {
    let before = scout();
    let after = Manifest::from_toml(
        &changed("net_allow     = [\"*.wikipedia.org\", \"arxiv.org\"]", "net_allow = [\"arxiv.org\", \"example.com\"]")
            .replace("  { class = \"net.write\",      decision = \"deny\"  },\n", "")
            .replace(
                "[[mcp_servers]]\nname    = \"notes\"\ncommand = \"/usr/local/bin/notes-mcp\"\nargs    = [\"--stdio\"]\nsecrets = { NOTES_TOKEN = \"keychain:notes-mcp\" }\n",
                "",
            )
            .replace("mcp_tools   = [{ tool = \"notes/search\", decision = \"allow\" }]\nmcp_trusted = [\"notes\"]\n", ""),
    )
    .expect("the update");
    let summary = after.summary(Some(&before));
    let items = &summary.items;
    assert_eq!(find(items, "example.com").change, Change::Added);
    assert_eq!(find(items, "wikipedia").change, Change::Removed);
    assert_eq!(find(items, "arxiv.org").change, Change::Unchanged);
    assert_eq!(
        find(items, "net.write").change,
        Change::Wider,
        "deny back to ask"
    );
    assert_eq!(
        find(items, "/usr/local/bin/notes-mcp").change,
        Change::Removed
    );
    assert!(summary.widens());

    let same = scout().summary(Some(&before));
    assert!(!same.widens(), "the same manifest asks for nothing more");
    assert!(
        same.items.iter().all(|i| i.change == Change::Unchanged),
        "{:#?}",
        same.items
    );
}

#[test]
fn tp_man_06_a_changed_command_or_secret_counts_as_wider() {
    let before = scout();
    let after = Manifest::from_toml(&changed(
        "command = \"/usr/local/bin/notes-mcp\"",
        "command = \"/opt/notes/bin/notes-mcp\"",
    ))
    .expect("moved");
    let summary = after.summary(Some(&before));
    assert_eq!(
        find(&summary.items, "/opt/notes/bin/notes-mcp").change,
        Change::Added
    );
    assert_eq!(
        find(&summary.items, "/usr/local/bin/notes-mcp").change,
        Change::Removed
    );
    assert!(summary.widens());
}
