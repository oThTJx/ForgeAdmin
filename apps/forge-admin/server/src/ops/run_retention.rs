//! Periodic retention for durable agent runs (feature `agent-run`).

use forge_run::{apply_retention, MemoryRunStore, RetentionPolicy, RetentionReport};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct RunRetentionConfig {
    pub policy: RetentionPolicy,
}

impl Default for RunRetentionConfig {
    fn default() -> Self {
        Self {
            policy: RetentionPolicy::default(),
        }
    }
}

/// Apply retention once against an in-process store (tests / single-node hosts).
pub fn run_retention_once(
    store: &MemoryRunStore,
    config: &RunRetentionConfig,
    mut on_purge_artifact: impl FnMut(&forge_run::RunId),
) -> RetentionReport {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    apply_retention(store, &config.policy, now, &mut on_purge_artifact)
}

/// Shared store handle for hosts that keep MemoryRunStore in DI.
pub type SharedRunStore = Arc<MemoryRunStore>;
