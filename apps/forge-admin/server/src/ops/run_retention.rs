//! Periodic retention for durable agent runs (feature `agent-run`).

use forge_run::{apply_retention, RetentionPolicy, RetentionReport, RunLifecycleStore};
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

/// Apply retention once against any lifecycle-capable store (memory or Postgres).
pub fn run_retention_once(
    store: &dyn RunLifecycleStore,
    config: &RunRetentionConfig,
    mut on_purge_artifact: impl FnMut(&forge_run::RunId),
) -> RetentionReport {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    apply_retention(store, &config.policy, now, &mut on_purge_artifact)
}

/// DI handle for the host lifecycle store (Postgres when `agent-run` is on).
#[derive(Clone)]
pub struct SharedRunStore(pub Arc<dyn RunLifecycleStore>);

impl SharedRunStore {
    pub fn new(store: Arc<dyn RunLifecycleStore>) -> Self {
        Self(store)
    }

    pub fn as_store(&self) -> &dyn RunLifecycleStore {
        self.0.as_ref()
    }
}
