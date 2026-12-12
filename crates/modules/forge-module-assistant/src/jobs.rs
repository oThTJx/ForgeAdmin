//! Retention sweep job for terminal assistant runs.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use forge_assistant::AssistantAgentStore;
use forge_jobs::{JobFuture, JobHandler, JobInvokeContext};
use serde_json::json;
use tracing::info;

use crate::runtime::AssistantRuntimeSlot;

/// Default: retain terminal runs older than 30 days.
pub const DEFAULT_RETENTION_SECS: u64 = 30 * 24 * 60 * 60;
pub const RETENTION_JOB_NAME: &str = "assistant.retain_terminal";

pub struct RetainTerminalJob {
    slot: AssistantRuntimeSlot,
    retention_secs: u64,
    batch_limit: usize,
}

impl RetainTerminalJob {
    pub fn new(slot: AssistantRuntimeSlot) -> Self {
        Self {
            slot,
            retention_secs: DEFAULT_RETENTION_SECS,
            batch_limit: 64,
        }
    }

    pub fn with_retention_secs(mut self, secs: u64) -> Self {
        self.retention_secs = secs;
        self
    }

    /// Direct store constructor for unit tests (no host slot).
    pub fn from_store(store: Arc<dyn AssistantAgentStore>) -> StoreRetainTerminalJob {
        StoreRetainTerminalJob {
            store,
            retention_secs: DEFAULT_RETENTION_SECS,
            batch_limit: 64,
        }
    }
}

impl JobHandler for RetainTerminalJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let state = self.slot.get().ok_or_else(|| {
                forge_jobs::JobError::Message("assistant runtime not initialized".into())
            })?;
            run_sweep(
                Arc::clone(&state.operator.turns.store),
                self.retention_secs,
                self.batch_limit,
            )
            .await
        })
    }
}

/// Test-facing handler that owns the store directly.
pub struct StoreRetainTerminalJob {
    store: Arc<dyn AssistantAgentStore>,
    retention_secs: u64,
    batch_limit: usize,
}

impl StoreRetainTerminalJob {
    pub fn with_retention_secs(mut self, secs: u64) -> Self {
        self.retention_secs = secs;
        self
    }
}

impl JobHandler for StoreRetainTerminalJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            run_sweep(
                Arc::clone(&self.store),
                self.retention_secs,
                self.batch_limit,
            )
            .await
        })
    }
}

async fn run_sweep(
    store: Arc<dyn AssistantAgentStore>,
    retention_secs: u64,
    batch_limit: usize,
) -> forge_jobs::JobResult<serde_json::Value> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cutoff = now.saturating_sub(retention_secs);
    let due = store
        .list_due_terminal(cutoff, batch_limit)
        .await
        .map_err(|e| forge_jobs::JobError::Message(e.to_string()))?;
    let scanned = due.len();
    let mut retained = 0usize;
    for (_ver, state, scope_key, actor, _tenant) in due {
        match store
            .retain_terminal(&actor, &scope_key, &state.run_id, true)
            .await
        {
            Ok(()) => retained = retained.saturating_add(1),
            Err(err) => {
                tracing::warn!(
                    run_id = %state.run_id,
                    error = %err,
                    "assistant retention failed"
                );
            }
        }
    }
    info!(
        scanned,
        retained,
        cutoff_unix = cutoff,
        "assistant retention sweep"
    );
    Ok(json!({
        "scanned": scanned,
        "retained": retained,
        "cutoff_unix": cutoff,
    }))
}
