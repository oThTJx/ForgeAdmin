//! Retention jobs: purge dead letters and finished job runs.

use forge_jobs::{JobFuture, JobHandler, JobInvokeContext, JobQueue, JobRunStore};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub const RETENTION_JOB_NAME: &str = "task.purge_dead_letters";
pub const RUN_RETENTION_JOB_NAME: &str = "task.purge_job_runs";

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

pub struct PurgeJobRunsJob {
    runs: Arc<dyn JobRunStore>,
}

impl PurgeJobRunsJob {
    pub fn new(runs: Arc<dyn JobRunStore>) -> Self {
        Self { runs }
    }
}

impl JobHandler for PurgeJobRunsJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let older = ctx
                .payload
                .get("older_than_secs")
                .and_then(|v| v.as_u64())
                .unwrap_or(7 * 24 * 3600);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let cutoff = now.saturating_sub(older);
            let purged = self.runs.purge_finished(cutoff).await?;
            Ok(serde_json::json!({ "purged": purged, "older_than_secs": older }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_jobs::{
        run_id, JobInvokeContext, JobPrincipal, JobRun, JobRunStatus, JobRunStore,
        MemoryJobRunStore,
    };
    use forge_kernel::context::{ExecutionContext, JobContext};
    use serde_json::json;

    #[tokio::test]
    async fn purge_job_runs_deletes_only_old_finished() {
        let runs = Arc::new(MemoryJobRunStore::new());
        runs.start(JobRun {
            id: run_id("old", 1),
            job_id: "old".into(),
            name: "demo.echo".into(),
            attempt: 1,
            delivery: 1,
            worker_id: "w".into(),
            status: JobRunStatus::Succeeded,
            scheduled_for: None,
            started_at: 1,
            finished_at: Some(1),
            duration_ms: Some(1),
            error: None,
            trace_id: None,
            schedule_id: None,
        })
        .await
        .unwrap();
        runs.finish(&run_id("old", 1), JobRunStatus::Succeeded, 1, 1, None)
            .await
            .unwrap();
        runs.start(JobRun {
            id: run_id("running", 1),
            job_id: "running".into(),
            name: "demo.echo".into(),
            attempt: 1,
            delivery: 1,
            worker_id: "w".into(),
            status: JobRunStatus::Running,
            scheduled_for: None,
            started_at: 1,
            finished_at: None,
            duration_ms: None,
            error: None,
            trace_id: None,
            schedule_id: None,
        })
        .await
        .unwrap();

        let job = PurgeJobRunsJob::new(runs.clone());
        let exec = ExecutionContext::new();
        let job_ctx = JobContext {
            execution: exec,
            job_id: "purge".into(),
            attempt: 1,
        };
        let principal = JobPrincipal::anonymous();
        let out = job
            .invoke(JobInvokeContext {
                job: &job_ctx,
                principal: &principal,
                payload: json!({ "older_than_secs": 0 }),
                tenant: forge_contracts::capability::TenantScope::Global,
                tenant_product_id: None,
            })
            .await
            .unwrap();
        // older_than_secs=0 => cutoff=now; finished_at=1 is purged
        assert_eq!(out["purged"], 1);
        assert!(runs.get(run_id("old", 1)).await.unwrap().is_none());
        assert!(runs.get(run_id("running", 1)).await.unwrap().is_some());
    }
}
