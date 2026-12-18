//! Queue backlog counts, retry once, dead-letter recovery (Task 13).

use forge_jobs::{
    JobDefinition, JobEnvelope, JobError, JobFuture, JobHandler, JobInvokeContext, JobOutcome,
    JobPrincipal, JobQueue, JobQueueStats, JobRegistry, JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct FlakyJob {
    hits: AtomicU32,
}

impl JobHandler for FlakyJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let n = self.hits.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Err(JobError::Message("boom".into()))
            } else {
                Ok(json!({ "ok": true }))
            }
        })
    }
}

#[tokio::test]
async fn backlog_counts_pending_running_failed() {
    let queue = Arc::new(MemoryJobQueue::new().with_lease(Duration::from_secs(30)));
    queue
        .enqueue(JobEnvelope::new(
            forge_jobs::TenantScope::Global,
            "a",
            json!({}),
        ))
        .await
        .unwrap();
    queue
        .enqueue(JobEnvelope::new(
            forge_jobs::TenantScope::Global,
            "b",
            json!({}),
        ))
        .await
        .unwrap();

    let claimed = queue.dequeue().await.unwrap().expect("claim");
    let stats = queue.stats().await.unwrap();
    assert_eq!(
        stats,
        JobQueueStats {
            pending: 1,
            running: 1,
            retrying: 0,
            failed: 0,
        }
    );

    queue
        .abandon(claimed.claim, false, "terminal")
        .await
        .unwrap();
    let stats = queue.stats().await.unwrap();
    assert_eq!(stats.failed, 1);
    assert_eq!(stats.running, 0);
    assert_eq!(stats.pending, 1);
}

#[tokio::test]
async fn retry_once_then_succeeds() {
    let queue = Arc::new(
        MemoryJobQueue::new()
            .with_lease(Duration::from_secs(30))
            .with_backoff_unit(Duration::from_millis(1)),
    );
    let mut registry = JobRegistry::new();
    let flaky = Arc::new(FlakyJob {
        hits: AtomicU32::new(0),
    });
    registry
        .register(
            JobDefinition::new("flaky").retryable(true).max_attempts(3),
            flaky.clone(),
        )
        .unwrap();
    let worker = JobWorker::new(registry, queue.clone());
    let principal = JobPrincipal::anonymous();

    worker
        .enqueue(&principal, "flaky", json!({}))
        .await
        .unwrap();

    let first = worker.run_once(&principal).await.expect("first");
    assert!(matches!(first, JobOutcome::Failed { .. }));
    tokio::time::sleep(Duration::from_millis(5)).await;
    let second = worker.run_once(&principal).await.expect("second");
    assert!(matches!(second, JobOutcome::Succeeded));

    assert!(flaky.hits.load(Ordering::SeqCst) >= 2);
    let stats = queue.stats().await.unwrap();
    assert_eq!(stats.failed, 0);
}

#[tokio::test]
async fn requeue_dead_letter_restores_pending() {
    let queue = MemoryJobQueue::new();
    let env = JobEnvelope::new(forge_jobs::TenantScope::Global, "x", json!({ "k": 1 }));
    let id = env.id.clone();
    queue.enqueue(env).await.unwrap();
    let claimed = queue.dequeue().await.unwrap().unwrap();
    queue.abandon(claimed.claim, false, "gone").await.unwrap();
    assert_eq!(queue.stats().await.unwrap().failed, 1);

    let restored = queue.requeue_dead_letter(&id).await.unwrap();
    assert_eq!(restored.id, id);
    assert_eq!(restored.attempt, 0);
    let stats = queue.stats().await.unwrap();
    assert_eq!(stats.failed, 0);
    assert_eq!(stats.pending, 1);
}
