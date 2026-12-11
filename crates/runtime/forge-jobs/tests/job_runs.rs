//! Durable job-run history (Plan B operability).

use forge_jobs::{
    run_id, JobDefinition, JobError, JobFuture, JobHandler, JobInvokeContext, JobOutcome,
    JobPrincipal, JobRegistry, JobRun, JobRunListQuery, JobRunStatus, JobRunStore,
    JobWorker, MemoryJobQueue, MemoryJobRunStore,
};
use serde_json::json;
use std::sync::Arc;

struct OkJob;

impl JobHandler for OkJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(ctx.payload) })
    }
}

struct FailJob;

impl JobHandler for FailJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Err(JobError::Failed("boom".into())) })
    }
}

#[tokio::test]
async fn memory_run_start_and_finish_round_trip() {
    let store = MemoryJobRunStore::new();
    let id = run_id("job-1", 2);
    store
        .start(JobRun {
            id: id.clone(),
            job_id: "job-1".into(),
            name: "demo.echo".into(),
            attempt: 1,
            delivery: 2,
            worker_id: "w1".into(),
            status: JobRunStatus::Running,
            scheduled_for: None,
            started_at: 100,
            finished_at: None,
            duration_ms: None,
            error: None,
            trace_id: Some("trace".into()),
            schedule_id: None,
        })
        .await
        .expect("start");

    store
        .finish(&id, JobRunStatus::Succeeded, 150, 50, None)
        .await
        .expect("finish");

    let got = store.get(id.clone()).await.expect("get").expect("present");
    assert_eq!(got.status, JobRunStatus::Succeeded);
    assert_eq!(got.duration_ms, Some(50));
    assert_eq!(got.finished_at, Some(150));

    let list = store
        .list(JobRunListQuery {
            status: Some(JobRunStatus::Succeeded),
            name: Some("demo.echo".into()),
            job_id: None,
            limit: 50,
            offset: 0,
        })
        .await
        .expect("list");
    assert_eq!(list.total, 1);
    assert_eq!(list.items[0].id, id);
}

#[tokio::test]
async fn worker_persists_run_for_successful_delivery() {
    let queue = Arc::new(MemoryJobQueue::new());
    let runs = Arc::new(MemoryJobRunStore::new());
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("ok"), Arc::new(OkJob))
        .unwrap();
    let worker = JobWorker::new(reg, queue.clone())
        .with_run_store(runs.clone(), "worker-a".into());
    let principal = JobPrincipal::anonymous();
    let env = worker
        .enqueue(&principal, "ok", json!({}))
        .await
        .unwrap();
    let outcome = worker.run_once(&principal).await.unwrap();
    assert_eq!(outcome, JobOutcome::Succeeded);
    let run = runs
        .get(run_id(&env.id, 1))
        .await
        .unwrap()
        .expect("run row");
    assert_eq!(run.status, JobRunStatus::Succeeded);
    assert_eq!(run.worker_id, "worker-a");
    assert_eq!(run.delivery, 1);
}

#[tokio::test]
async fn worker_persists_dead_run_on_terminal_failure() {
    let queue = Arc::new(MemoryJobQueue::new());
    let runs = Arc::new(MemoryJobRunStore::new());
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new("boom").retryable(false),
        Arc::new(FailJob),
    )
    .unwrap();
    let worker = JobWorker::new(reg, queue)
        .with_run_store(runs.clone(), "worker-b".into());
    let principal = JobPrincipal::anonymous();
    let env = worker
        .enqueue(&principal, "boom", json!({}))
        .await
        .unwrap();
    let outcome = worker.run_once(&principal).await.unwrap();
    assert!(matches!(outcome, JobOutcome::DeadLettered { .. }));
    let run = runs
        .get(run_id(&env.id, 1))
        .await
        .unwrap()
        .expect("run row");
    assert_eq!(run.status, JobRunStatus::Dead);
    assert!(run.error.as_deref().unwrap_or("").contains("boom"));
}
