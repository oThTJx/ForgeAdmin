//! Admin-vault AI credentials (HotSwap; no process env mutation).

use forge_kernel::HotSwap;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct AiVaultSnapshot {
    pub api_key: String,
    pub base_url: String,
    /// Deprecated routing hint; Purpose map owns model selection.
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
