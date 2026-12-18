//! Crash-safe delivery cap: poison jobs dead-letter before the handler runs.

use forge_jobs::{
    JobDefinition, JobEnvelope, JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal,
    JobQueue, JobRegistry, JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Counting(Arc<AtomicUsize>);

impl JobHandler for Counting {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        let hits = self.0.clone();
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(json!(null))
        })
    }
}

#[tokio::test]
async fn max_deliveries_dead_letters_before_handler() {
    let queue = Arc::new(MemoryJobQueue::new().with_lease(std::time::Duration::from_millis(1)));
    let hits = Arc::new(AtomicUsize::new(0));

    let mut registry = JobRegistry::new();
    registry
        .register(
            JobDefinition::new("poison").max_attempts(1),
            Arc::new(Counting(hits.clone())),
        )
        .expect("register");

    queue
        .enqueue(JobEnvelope::new(
            forge_jobs::TenantScope::Global,
            "poison",
            json!({}),
        ))
        .await
        .expect("enqueue");

    // effective cap is max_attempts + 2 = 3; make the next claim delivery 4.
    for _ in 0..3 {
        queue.dequeue().await.unwrap().expect("crash claim");
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
    }

    let worker = JobWorker::new(registry, queue.clone());
    let outcome = worker
        .run_once(&JobPrincipal::anonymous())
        .await
        .expect("outcome");

    assert!(
        matches!(outcome, JobOutcome::DeadLettered { .. }),
        "got {outcome:?}"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0, "handler must not run");
    assert_eq!(queue.dead_letters().len(), 1);
    assert_eq!(queue.len().await.unwrap(), 0);
}
