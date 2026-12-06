//! Dead-letter retention job: purge rows older than `older_than_secs` (default 30d).

use forge_jobs::{JobFuture, JobHandler, JobInvokeContext, JobQueue};
use std::sync::Arc;

pub const RETENTION_JOB_NAME: &str = "task.purge_dead_letters";

pub struct PurgeDeadLettersJob {
    queue: Arc<dyn JobQueue>,
}

impl PurgeDeadLettersJob {
    pub fn new(queue: Arc<dyn JobQueue>) -> Self {
        Self { queue }
    }
}

impl JobHandler for PurgeDeadLettersJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let older = ctx
                .payload
                .get("older_than_secs")
                .and_then(|v| v.as_u64())
                .unwrap_or(30 * 24 * 3600);
            let purged = self.queue.purge_dead_letters(older).await?;
            Ok(serde_json::json!({ "purged": purged, "older_than_secs": older }))
        })
    }
}
