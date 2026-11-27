//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-jobs --features postgres -- --ignored`

#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_jobs::{
    JobDefinition, JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal, JobQueue,
    JobRegistry, JobWorker, PgJobQueue,
};
use serde_json::json;
use std::sync::Arc;

struct OkJob;

impl JobHandler for OkJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(ctx.payload) })
    }
}

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_job_queue_enqueue_drain() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = Arc::new(PgJobQueue::new(db));
    queue.ensure_schema().await.expect("schema");

    let job_name = format!("pg_smoke_{}", uuid::Uuid::new_v4());
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new(job_name.clone()), Arc::new(OkJob));
    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, job_name, json!({"via": "pg"}))
        .await
        .unwrap();
    assert_eq!(queue.len().await.unwrap(), 1);
    let outcomes = worker.drain(&principal).await;
    assert_eq!(outcomes, vec![JobOutcome::Succeeded]);
    assert_eq!(queue.len().await.unwrap(), 0);
}
