//! MCP servers' secrets (M5 item 6; security model T29; TP-MCP-40). A server's list names a
//! Keychain item for each secret (`keychain:<item>`); the value lives only there, in its own item
//! (`corral.mcp.<item>` in the app), read when the server starts. Item names are plain, values
//! are bounded tokens, and a value never prints.

use corral_secrets::{McpSecrets, MemoryMcpSecrets, Secret, SecretError};

const TOKEN: &str = "notes-token-Qm4sXv81Lp2"; // gitleaks:allow (made-up test token)

#[test]
fn tp_mcp_40_a_secret_is_kept_under_its_item_and_removed() {
    let store = MemoryMcpSecrets::default();
    assert!(store.get_mcp("notes-mcp").expect("read").is_none());
    store
        .set_mcp("notes-mcp", &Secret::token(TOKEN).expect("token"))
        .expect("saved");
    assert_eq!(
        store
            .get_mcp("notes-mcp")
            .expect("read")
            .expect("there")
            .expose(),
        TOKEN
    );
    assert!(
        store.get_mcp("calendar").expect("read").is_none(),
        "each item is its own"
    );
    store.delete_mcp("notes-mcp").expect("removed");
    store
        .delete_mcp("notes-mcp")
        .expect("removing what isn't there is fine");
    assert!(store.get_mcp("notes-mcp").expect("read").is_none());
}

#[test]
fn tp_mcp_40_item_names_are_plain() {
    let store = MemoryMcpSecrets::default();
    let token = Secret::token(TOKEN).expect("token");
    for bad in ["", "a b", "notes/mcp", "nötes", &"x".repeat(129)] {
        assert_eq!(
            store.set_mcp(bad, &token),
            Err(SecretError::BadItem),
            "{bad:?}"
        );
        assert_eq!(
            store.get_mcp(bad).err(),
            Some(SecretError::BadItem),
            "{bad:?}"
        );
    }
    assert!(store.set_mcp("notes.mcp_2-x", &token).is_ok());
}
