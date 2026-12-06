//! Scheduled retention job for durable agent runs (feature `agent-run`).

use crate::ops::{run_retention_once, RunRetentionConfig, SharedRunStore};
use forge_jobs::{JobFuture, JobHandler, JobInvokeContext};

pub const RUN_RETENTION_JOB_NAME: &str = "agent.runs.retention";

pub struct PurgeAgentRunsJob {
    store: SharedRunStore,
    config: RunRetentionConfig,
}

impl PurgeAgentRunsJob {
    pub fn new(store: SharedRunStore) -> Self {
        Self {
            store,
            config: RunRetentionConfig::default(),
        }
    }
}

impl JobHandler for PurgeAgentRunsJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let report = run_retention_once(self.store.as_store(), &self.config, |_| {});
            tracing::info!(
                purged = report.purged.len(),
                retained_failed = report.retained_failed.len(),
                "agent run retention complete"
            );
            Ok(serde_json::json!({
                "purged": report.purged.iter().map(|id| id.0.clone()).collect::<Vec<_>>(),
                "retained_failed": report.retained_failed.len(),
            }))
        })
    }
}

/// Test/helper entry for one-shot retention without the job queue.
pub fn invoke_retention(store: &dyn forge_run::RunLifecycleStore) -> forge_run::RetentionReport {
    run_retention_once(store, &RunRetentionConfig::default(), |_| {})
}
