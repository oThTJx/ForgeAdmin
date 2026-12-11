//! Terminal failures must be recorded, not silently dropped (Memory / File queues).

use forge_jobs::{
    FileJobQueue, JobDefinition, JobError, JobFuture, JobHandler, JobInvokeContext, JobOutcome,
    JobPrincipal, JobQueue, JobRegistry, JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::Arc;

struct FailJob;

impl JobHandler for FailJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Err(JobError::Message("boom".into())) })
    }
}

fn registry() -> JobRegistry {
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new("boom").retryable(false),
        Arc::new(FailJob),
    )
    .expect("register");
    reg
}

#[tokio::test]
async fn memory_queue_records_dead_letter() {
    let queue = Arc::new(MemoryJobQueue::new());
    let worker = JobWorker::new(registry(), queue.clone());
    let principal = JobPrincipal::anonymous();

    let env = worker
        .enqueue(&principal, "boom", json!({"x": 1}))
        .await
        .expect("enqueue");
    let outcome = worker.run_once(&principal).await.expect("run");
    assert!(matches!(outcome, JobOutcome::DeadLettered { .. }));

    let dead = queue.dead_letters();
    assert_eq!(dead.len(), 1, "terminal failure must be dead-lettered");
    assert_eq!(dead[0].0.id, env.id);
    assert_eq!(dead[0].1, "boom");
    assert_eq!(dead[0].0.deliveries, 1);
}

#[tokio::test]
async fn file_queue_records_dead_letter() {
    let dir = std::env::temp_dir().join(format!(
        "forge_jobs_dead_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("queue.json");
    let queue = Arc::new(FileJobQueue::open(&path).expect("open"));
    let worker = JobWorker::new(registry(), queue.clone());
    let principal = JobPrincipal::anonymous();

    let env = worker
        .enqueue(&principal, "boom", json!({"x": 2}))
        .await
        .expect("enqueue");
    let outcome = worker.run_once(&principal).await.expect("run");
    assert!(matches!(outcome, JobOutcome::DeadLettered { .. }));

    let dead = queue.dead_letters().expect("dead letters");
    assert_eq!(dead.len(), 1, "terminal failure must be persisted");
    assert_eq!(dead[0].envelope.id, env.id);
    assert!(dead[0].error.contains("boom"));
    assert_eq!(dead[0].envelope.deliveries, 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn memory_requeue_and_discard_dead_letter() {
    let queue = Arc::new(MemoryJobQueue::new());
    let worker = JobWorker::new(registry(), queue.clone());
    let principal = JobPrincipal::anonymous();
    let env = worker
        .enqueue(&principal, "boom", json!({}))
        .await
        .expect("enqueue");
    let _ = worker.run_once(&principal).await.expect("run");
    assert_eq!(queue.dead_letters().len(), 1);

    let again = queue.requeue_dead_letter(&env.id).await.expect("requeue");
    assert_eq!(again.id, env.id);
    assert_eq!(again.attempt, 0);
    assert!(queue.dead_letters().is_empty());
    assert_eq!(queue.len().await.expect("len"), 1);

    let _ = worker.run_once(&principal).await.expect("run again");
    assert_eq!(queue.dead_letters().len(), 1);
    queue.discard_dead_letter(&env.id).await.expect("discard");
    assert!(queue.dead_letters().is_empty());
}
