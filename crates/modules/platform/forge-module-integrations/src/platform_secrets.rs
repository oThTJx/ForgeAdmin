//! Platform secret helpers shared by host boot (env + in-memory vault).
//!
//! AI model credentials live in `forge.module.ai` via [`forge_secret::SecretStore`]
//! refs (`ai/credential/<id>`). This module no longer carries a HotSwap AI vault.

use forge_secret::{
    CompositeSecretStore, EnvSecretStore, MemorySecretStore, SecretStore, SecretStoreSlot,
};
use std::sync::Arc;

/// Empty platform secret store (env + in-memory vault).
pub fn empty_platform_secrets() -> Arc<dyn SecretStore> {
    Arc::new(CompositeSecretStore::new(
        EnvSecretStore::new(),
        MemorySecretStore::default(),
    ))
}

pub fn platform_secrets_slot(store: Arc<dyn SecretStore>) -> SecretStoreSlot {
    SecretStoreSlot::new(store)
}
