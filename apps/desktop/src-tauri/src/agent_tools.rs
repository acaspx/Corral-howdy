//! An agent's tools in the app (M3 item 3.4, TP-TOOL-13..14): wiring only. What each call may do
//! is the policy's decision (`corral-policy`), and where files may go is the sandbox's
//! (`corral-tools::fs`).
//!
//! - **Its own folder.** Each agent works in `~/Corral/<Name>` (security model: "Sandbox root per
//!   agent"), made if it's missing. If it can't be made, the agent gets no tools.
//! - **The file tools** (`fs.read`, `fs.write`, `fs.delete`) over that folder, under the agent's
//!   own policy (`agent_policies`), the default unless it was edited: by default reading is
//!   allowed, writing asks, deleting asks at high risk.
//! - **One desk.** Checkpoints wait on the app's desk, where the card's answers go.
//! - **Random IDs.** A checkpoint's ID is what makes an answer single use, so IDs come from the
//!   operating system's random source (128 bits).
//! - **MCP servers' tools** (TP-MCP-44): an agent's servers' tools join its file tools
//!   ([`file_tools_with`]), each decided as `mcp.call` by its own rule.
//! - **Provider-side tools** (TP-PROV-14): an agent the user gave one runs under its own policy
//!   with one rule more, allowing `provider_tools`.
//!   Whether a run gets the tool is the policy's decision (`corral_adapters::agent::allows`).

use corral_adapters::agent::ToolSetup;
use corral_policy::{Policy, Profile};
use corral_tools::fs::{FsDelete, FsRead, FsWrite, Sandbox};
use corral_tools::{CheckpointDesk, IdSource, Tool, ToolGateway};
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The folder an agent named `name` works in: `<home>/Corral/<name>`.
pub fn agent_folder(home: &Path, name: &str) -> PathBuf {
    home.join("Corral").join(name)
}

/// The file tools over `folder` (made if missing), under the default policy, with checkpoints on
/// `desk` and random IDs. An error says which folder couldn't be used.
pub fn file_tools(folder: &Path, desk: Arc<CheckpointDesk>) -> Result<ToolSetup, String> {
    file_tools_under(folder, desk, Policy::new(Profile::default()))
}

/// The file tools over `folder` as [`file_tools`] makes them, under the agent's own `policy`
/// (TP-PED-06).
pub fn file_tools_under(
    folder: &Path,
    desk: Arc<CheckpointDesk>,
    policy: Policy,
) -> Result<ToolSetup, String> {
    file_tools_with(folder, desk, policy, |_, _| Vec::new()).map(|(setup, _)| setup)
}

/// The file tools as [`file_tools_under`] makes them, plus whatever `more` registers (an agent's
/// MCP servers' tools, TP-MCP-44). Returns the tools and what `more` said was missing.
pub fn file_tools_with(
    folder: &Path,
    desk: Arc<CheckpointDesk>,
    policy: Policy,
    more: impl FnOnce(&mut ToolGateway, &Policy) -> Vec<String>,
) -> Result<(ToolSetup, Vec<String>), String> {
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("couldn't make {}: {e}", folder.display()))?;
    let sandbox = Arc::new(
        Sandbox::new([folder.to_path_buf()])
            .map_err(|e| format!("couldn't use {}: {e}", folder.display()))?,
    );
    let tools: [Arc<dyn Tool>; 3] = [
        Arc::new(FsRead::new(Arc::clone(&sandbox))),
        Arc::new(FsWrite::new(Arc::clone(&sandbox))),
        Arc::new(FsDelete::new(sandbox)),
    ];
    let mut gateway = ToolGateway::new();
    for tool in tools {
        gateway
            .register(tool)
            .map_err(|e| format!("couldn't set up the file tools: {e}"))?;
    }
    let said = more(&mut gateway, &policy);
    Ok((
        ToolSetup {
            policy,
            gateway: Arc::new(gateway),
            desk,
            ids: random_ids(),
        },
        said,
    ))
}

/// The tools an ACP agent's permission requests are decided as (`corral_adapters::acp::
/// permission_tools`), under `policy`, with checkpoints on `desk`, for an agent working in
/// `folder` (made if missing: the agent starts there). It gets no file tools: it carries out what
/// it's allowed itself (TP-ACP-09, 16).
pub fn permission_tools_under(
    folder: &Path,
    desk: Arc<CheckpointDesk>,
    policy: Policy,
) -> Result<ToolSetup, String> {
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("couldn't make {}: {e}", folder.display()))?;
    let mut gateway = ToolGateway::new();
    for tool in corral_adapters::acp::permission_tools() {
        gateway
            .register(tool)
            .map_err(|e| format!("couldn't set up the permission requests: {e}"))?;
    }
    Ok(ToolSetup {
        policy,
        gateway: Arc::new(gateway),
        desk,
        ids: random_ids(),
    })
}

/// `setup` with one rule more, allowing provider-side tools: the same tools, desk and IDs, and
/// the agent's own rules otherwise (TP-PED-06).
pub fn allowing_provider_tools(setup: ToolSetup) -> Result<ToolSetup, String> {
    Ok(ToolSetup {
        policy: setup.policy.allowing_provider_tools(),
        ..setup
    })
}

/// 128 random bits as 32 lowercase hex characters, from the operating system.
pub fn random_id() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        // The OS source doesn't fail on macOS. If it ever did, fall back to two hashes keyed
        // from the OS's randomness at startup, which are still unguessable from outside.
        let keyed = RandomState::new();
        let (a, b) = (keyed.hash_one(1u8), keyed.hash_one(2u8));
        bytes[..8].copy_from_slice(&a.to_le_bytes());
        bytes[8..].copy_from_slice(&b.to_le_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A source of [`random_id`]s, for tool calls and checkpoints.
pub fn random_ids() -> IdSource {
    Arc::new(random_id)
}
