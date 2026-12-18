//! Trait-object queue surface: dead-letter read + registry definitions.

use forge_jobs::{
    JobDefinition, JobEnvelope, JobFuture, JobHandler, JobInvokeContext, JobPrincipal, JobQueue,
    JobRegistry, JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct Noop;

impl JobHandler for Noop {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async { Ok(json!(null)) })
    }
}

#[tokio::test]
async fn dead_letters_reachable_via_trait_object() {
    let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
    queue
        .enqueue(JobEnvelope::new(
            forge_jobs::TenantScope::Global,
            "demo",
            json!({}),
        ))
        .await
        .expect("enqueue");
    let claimed = queue.dequeue().await.expect("dequeue").expect("job");
    queue
        .abandon(claimed.claim, false, "boom")
        .await
        .expect("abandon");

    let dead = queue.dead_letters().await.expect("dead letters");
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].envelope.name, "demo");
    assert_eq!(dead[0].error, "boom");
}

#[tokio::test]
async fn run_forever_processes_then_cancels() {
    struct Count(Arc<AtomicUsize>);
    impl JobHandler for Count {
        fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
            let hits = self.0.clone();
            Box::pin(async move {
                hits.fetch_add(1, Ordering::SeqCst);
                Ok(json!(null))
            })
        }
    }

    let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
    let hits = Arc::new(AtomicUsize::new(0));
    let mut registry = JobRegistry::new();
    registry
        .register(JobDefinition::new("count"), Arc::new(Count(hits.clone())))
        .expect("register count");

    let worker = JobWorker::new(registry, queue.clone());
    let cancel = worker.cancellation().clone();
    let handle = tokio::spawn(async move {
        let principal = JobPrincipal::anonymous();
        worker
            .run_forever(&principal, Duration::from_millis(10))
            .await;
    });

    queue
        .enqueue(JobEnvelope::new(
            forge_jobs::TenantScope::Global,
            "count",
            json!({}),
        ))
        .await
        .expect("enqueue");
    for _ in 0..100 {
        if hits.load(Ordering::SeqCst) >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn registry_definitions_sorted() {
    let mut registry = JobRegistry::new();
    registry
        .register(JobDefinition::new("b.job"), Arc::new(Noop))
        .expect("register b");
    registry
        .register(JobDefinition::new("a.job"), Arc::new(Noop))
        .expect("register a");
    let err = registry
        .register(JobDefinition::new("a.job"), Arc::new(Noop))
        .expect_err("duplicate");
    assert!(matches!(
        err,
        forge_jobs::JobError::DuplicateJob(name) if name == "a.job"
    ));
    let names: Vec<_> = registry.definitions().into_iter().map(|d| d.name).collect();
    assert_eq!(names, vec!["a.job", "b.job"]);
}
