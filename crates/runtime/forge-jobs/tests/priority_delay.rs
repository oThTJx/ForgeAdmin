use forge_jobs::{EnqueueOptions, JobEnvelope, JobQueue, MemoryJobQueue};
use serde_json::json;
use std::time::{Duration, SystemTime};

#[tokio::test]
async fn higher_priority_executes_first_among_available() {
    let queue = MemoryJobQueue::new();
    queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"p": 1})),
            EnqueueOptions::new().priority(1),
        )
        .await
        .unwrap();
    queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"p": 10})),
            EnqueueOptions::new().priority(10),
        )
        .await
        .unwrap();
    queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"p": 5})),
            EnqueueOptions::new().priority(5),
        )
        .await
        .unwrap();

    let first = queue.dequeue().await.unwrap().expect("first");
    assert_eq!(first.envelope.payload["p"], json!(10));
    let second = queue.dequeue().await.unwrap().expect("second");
    assert_eq!(second.envelope.payload["p"], json!(5));
    let third = queue.dequeue().await.unwrap().expect("third");
    assert_eq!(third.envelope.payload["p"], json!(1));
}

#[tokio::test]
async fn future_available_at_jobs_are_not_claimed() {
    let queue = MemoryJobQueue::new();
    let later = SystemTime::now() + Duration::from_secs(3600);
    queue
        .enqueue_with(
            JobEnvelope::new(
                forge_jobs::TenantScope::Global,
                "demo",
                json!({"when": "later"}),
            ),
            EnqueueOptions::new().available_at(later).priority(100),
        )
        .await
        .unwrap();
    queue
        .enqueue_with(
            JobEnvelope::new(
                forge_jobs::TenantScope::Global,
                "demo",
                json!({"when": "now"}),
            ),
            EnqueueOptions::new().priority(1),
        )
        .await
        .unwrap();

    let claimed = queue.dequeue().await.unwrap().expect("now job");
    assert_eq!(claimed.envelope.payload["when"], json!("now"));
    assert!(queue.dequeue().await.unwrap().is_none());
    // Claimed job stays leased in the queue; delayed job remains unclaimable.
    assert_eq!(queue.len().await.unwrap(), 2);
}
