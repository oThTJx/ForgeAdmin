//! Admin-vault AI credentials (HotSwap; no process env mutation).

use forge_kernel::HotSwap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct AiVaultSnapshot {
    pub api_key: String,
    pub base_url: String,
    pub default_model: String,
}

/// Process-wide replaceable AI credentials from `openai_compat` vault.
pub type SharedAiVault = Arc<HotSwap<Option<AiVaultSnapshot>>>;

pub struct AiVaultSlot(pub SharedAiVault);

pub fn empty_ai_vault() -> SharedAiVault {
    HotSwap::shared(Arc::new(None))
}
