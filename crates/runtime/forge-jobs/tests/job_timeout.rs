//! Per-definition handler timeout must fail the job, not wedge the worker.

use forge_jobs::{
    JobDefinition, JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal, JobRegistry,
    JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

struct HangingJob;

impl JobHandler for HangingJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok(json!({ "late": true }))
        })
    }
}

#[tokio::test]
async fn timeout_is_dead_lettered_without_blocking_the_worker() {
    let mut registry = JobRegistry::new();
    registry
        .register(
            JobDefinition::new("hang")
                .retryable(false)
                .timeout(Duration::from_millis(25)),
            Arc::new(HangingJob),
        )
        .expect("register");

    let queue = Arc::new(MemoryJobQueue::new());
    let worker = JobWorker::new(registry, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "hang", json!({}))
        .await
        .expect("enqueue");

    let started = std::time::Instant::now();
    let outcome = worker.run_once(&principal).await.expect("run");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "timeout must cancel the handler promptly"
    );
    match outcome {
        JobOutcome::DeadLettered { message } => {
            assert!(message.contains("timed out"), "{message}")
        }
        other => panic!("expected DeadLettered, got {other:?}"),
    }
    assert_eq!(queue.dead_letters().len(), 1);
}
