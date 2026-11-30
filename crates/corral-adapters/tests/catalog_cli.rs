//! CLI agents in the corral (M5; ADR-017, TP-ACP-16). A CLI agent joins the corral once the user
//! adds it, and only while the key it runs on is connected: Claude Code runs on the Anthropic key,
//! never a Claude plan. It's its own agent, beside the provider's own.

use corral_adapters::catalog::{CliAgent, cli_agents_for, provider_of};
use corral_core::corral_view::AgentCard;
use corral_core::ids::AgentId;
use corral_secrets::Provider;

#[test]
fn tp_acp_16_claude_code_is_its_own_agent() {
    assert_eq!(
        CliAgent::ClaudeCode.agent_card(),
        AgentCard {
            id: AgentId::from("claude-code"),
            name: "Claude Code".into(),
            monogram: "CC".into(),
        }
    );
    assert_eq!(CliAgent::ClaudeCode.provider(), Provider::Anthropic);
    assert_eq!(
        CliAgent::from_agent(&AgentId::from("claude-code")),
        Some(CliAgent::ClaudeCode)
    );
    assert_eq!(CliAgent::from_agent(&AgentId::from("claude")), None);
    // It's not the provider's own agent.
    assert_eq!(provider_of(&AgentId::from("claude-code")), None);
}

#[test]
fn tp_acp_16_an_added_cli_agent_shows_only_with_its_key() {
    let added = [CliAgent::ClaudeCode];
    let ids = |cards: Vec<AgentCard>| -> Vec<String> {
        cards.into_iter().map(|c| c.id.to_string()).collect()
    };
    assert_eq!(
        ids(cli_agents_for(&[Provider::Anthropic], &added)),
        ["claude-code"]
    );
    assert!(
        cli_agents_for(&[Provider::Xai, Provider::OpenAi], &added).is_empty(),
        "no Anthropic key"
    );
    assert!(
        cli_agents_for(&[Provider::Anthropic], &[]).is_empty(),
        "not added"
    );
}
