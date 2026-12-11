//! A panicking handler must not kill the worker loop or lose the trigger.

use forge_jobs::{
    JobDefinition, JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal, JobRegistry,
    JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::Arc;

struct PanicJob;

impl JobHandler for PanicJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { panic!("handler exploded") })
    }
}

struct OkJob;

impl JobHandler for OkJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(ctx.payload) })
    }
}

#[tokio::test]
async fn panic_is_dead_lettered_and_worker_keeps_draining() {
    let mut registry = JobRegistry::new();
    registry
        .register(
            JobDefinition::new("panic").retryable(false),
            Arc::new(PanicJob),
        )
        .expect("register panic");
    registry
        .register(JobDefinition::new("ok"), Arc::new(OkJob))
        .expect("register ok");

    let queue = Arc::new(MemoryJobQueue::new());
    let worker = JobWorker::new(registry, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "panic", json!({ "n": 1 }))
        .await
        .expect("enqueue panic");
    worker
        .enqueue(&principal, "ok", json!({ "n": 2 }))
        .await
        .expect("enqueue ok");

    let outcomes = worker.drain(&principal).await;
    assert_eq!(outcomes.len(), 2, "both jobs must be processed");
    match &outcomes[0] {
        JobOutcome::DeadLettered { message } => {
            assert!(
                message.contains("panic"),
                "panic must be reported as a dead letter: {message}"
            );
        }
        other => panic!("expected DeadLettered for panic job, got {other:?}"),
    }
    assert_eq!(outcomes[1], JobOutcome::Succeeded);
    assert_eq!(
        queue.dead_letters().len(),
        1,
        "non-retryable panic must be dead-lettered"
    );
}
