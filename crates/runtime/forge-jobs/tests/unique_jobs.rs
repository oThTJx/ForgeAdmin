use forge_jobs::{
    EnqueueOptions, EnqueueResult, JobEnvelope, JobQueue, MemoryJobQueue,
};
use serde_json::json;

#[tokio::test]
async fn repeated_unique_key_returns_existing_pending_id() {
    let queue = MemoryJobQueue::new();
    let first = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({"n": 1})),
            EnqueueOptions::new().unique_key("invoice:42"),
        )
        .await
        .expect("enqueue");
    assert!(first.is_enqueued());

    let second = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({"n": 2})),
            EnqueueOptions::new().unique_key("invoice:42"),
        )
        .await
        .expect("enqueue");
    match second {
        EnqueueResult::AlreadyPending { job_id } => assert_eq!(job_id, first.job_id()),
        other => panic!("expected AlreadyPending, got {other:?}"),
    }
    assert_eq!(queue.len().await.unwrap(), 1);
}

#[tokio::test]
async fn completed_unique_job_allows_new_enqueue() {
    let queue = MemoryJobQueue::new();
    let first = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({})),
            EnqueueOptions::new().unique_key("once"),
        )
        .await
        .unwrap();
    let claimed = queue.dequeue().await.unwrap().expect("claim");
    assert_eq!(claimed.id, first.job_id());
    queue.complete(&claimed.id).await.unwrap();

    let again = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({"round": 2})),
            EnqueueOptions::new().unique_key("once"),
        )
        .await
        .unwrap();
    assert!(again.is_enqueued());
    assert_ne!(again.job_id(), first.job_id());
}

#[tokio::test]
async fn running_unique_job_allows_new_pending_by_default() {
    let queue = MemoryJobQueue::new().with_lease(std::time::Duration::from_secs(30));
    let first = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({})),
            EnqueueOptions::new().unique_key("run"),
        )
        .await
        .unwrap();
    let _running = queue.dequeue().await.unwrap().expect("claim");

    let second = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({"n": 2})),
            EnqueueOptions::new().unique_key("run"),
        )
        .await
        .unwrap();
    assert!(
        second.is_enqueued(),
        "default unique scope excludes running leases"
    );
    assert_ne!(second.job_id(), first.job_id());
    assert_eq!(queue.len().await.unwrap(), 2);
}

#[tokio::test]
async fn dedupe_running_blocks_second_enqueue() {
    let queue = MemoryJobQueue::new().with_lease(std::time::Duration::from_secs(30));
    let first = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({})),
            EnqueueOptions::new().unique_key("run").dedupe_running(),
        )
        .await
        .unwrap();
    let _running = queue.dequeue().await.unwrap().expect("claim");

    let second = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({"n": 2})),
            EnqueueOptions::new().unique_key("run").dedupe_running(),
        )
        .await
        .unwrap();
    match second {
        EnqueueResult::AlreadyPending { job_id } => assert_eq!(job_id, first.job_id()),
        other => panic!("expected AlreadyPending, got {other:?}"),
    }
}
