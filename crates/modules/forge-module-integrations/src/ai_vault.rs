//! Admin-vault AI credentials (HotSwap; no process env mutation).
//!
//! Platform [`forge_secret::SecretStore`] is the durable/ref-based secret seam
//! (`ai/credential/<id>`). [`AiVaultState`] remains the live HotSwap map used by
//! the current OpenAI-compat gateway until the unified AI Module cutover.

use forge_kernel::HotSwap;
use forge_secret::{
    CompositeSecretStore, EnvSecretStore, MemorySecretStore, SecretStore, SecretStoreSlot,
};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct AiVaultSnapshot {
    pub api_key: String,
    pub base_url: String,
    /// Optional upstream model hint for vault probes (not a business RouteKey).
    pub default_model: String,
}

/// Live credential map keyed by provider name (`openai`, …).
#[derive(Debug, Clone, Default)]
pub struct AiVaultState {
    pub by_provider: BTreeMap<String, AiVaultSnapshot>,
}

impl AiVaultState {
    pub fn get(&self, provider: &str) -> Option<&AiVaultSnapshot> {
        self.by_provider.get(provider)
    }

    pub fn insert(&mut self, provider: impl Into<String>, snap: AiVaultSnapshot) {
        self.by_provider.insert(provider.into(), snap);
    }

    pub fn remove(&mut self, provider: &str) {
        self.by_provider.remove(provider);
    }
}

/// Process-wide replaceable AI credentials from Admin vault / AI policy.
pub type SharedAiVault = Arc<HotSwap<AiVaultState>>;

#[derive(Clone)]
pub struct AiVaultSlot(pub SharedAiVault);

pub fn empty_ai_vault() -> SharedAiVault {
    HotSwap::shared(Arc::new(AiVaultState::default()))
}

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
