//! MCP servers' secrets (M5 item 6; security model T29; TP-MCP-40). A server's list names a
//! Keychain item for each secret (`keychain:<item>`); the value lives only in that item
//! (`<prefix>.mcp.<item>`, account `secret`, in the app), read when the server starts. Values are
//! [`Secret::token`]s: printable ASCII without spaces, bounded, never printed.

use crate::{Secret, SecretError};
use std::collections::HashMap;
use std::sync::Mutex;
use zeroize::Zeroizing;

/// The longest item name.
pub const MAX_MCP_ITEM: usize = 128;

/// Whether `item` is a name an MCP secret's Keychain item can have: 1 to [`MAX_MCP_ITEM`] of
/// ASCII letters, digits, `.`, `-` and `_`, as in a server list's `keychain:<item>`.
pub fn mcp_item_ok(item: &str) -> bool {
    !item.is_empty()
        && item.len() <= MAX_MCP_ITEM
        && item
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Where MCP servers' secrets are kept: the Keychain in the app, memory in tests.
pub trait McpSecrets: Send + Sync {
    /// The secret in `item`, if there is one.
    fn get_mcp(&self, item: &str) -> Result<Option<Secret>, SecretError>;
    /// Sets or replaces it.
    fn set_mcp(&self, item: &str, secret: &Secret) -> Result<(), SecretError>;
    /// Removes it. Removing what isn't there is fine.
    fn delete_mcp(&self, item: &str) -> Result<(), SecretError>;
}

/// MCP secrets in memory, for tests and non-macOS builds. Wiped when dropped.
#[derive(Default)]
pub struct MemoryMcpSecrets(Mutex<HashMap<String, Zeroizing<String>>>);

impl McpSecrets for MemoryMcpSecrets {
    fn get_mcp(&self, item: &str) -> Result<Option<Secret>, SecretError> {
        if !mcp_item_ok(item) {
            return Err(SecretError::BadItem);
        }
        let items = self.0.lock().map_err(|_| SecretError::Poisoned)?;
        items
            .get(item)
            .map(|value| Secret::token(value.as_str()))
            .transpose()
    }

    fn set_mcp(&self, item: &str, secret: &Secret) -> Result<(), SecretError> {
        if !mcp_item_ok(item) {
            return Err(SecretError::BadItem);
        }
        let mut items = self.0.lock().map_err(|_| SecretError::Poisoned)?;
        items.insert(item.to_owned(), Zeroizing::new(secret.expose().to_owned()));
        Ok(())
    }

    fn delete_mcp(&self, item: &str) -> Result<(), SecretError> {
        if !mcp_item_ok(item) {
            return Err(SecretError::BadItem);
        }
        let mut items = self.0.lock().map_err(|_| SecretError::Poisoned)?;
        items.remove(item);
        Ok(())
    }
}
