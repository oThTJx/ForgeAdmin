use forge_jobs::{
    EnqueueOptions, EnqueueResult, FileJobQueue, JobEnvelope, JobQueue, MemoryJobQueue,
};
use serde_json::json;

/// `EnqueueOptions::default()` must not erase fields already set on the
/// envelope (payment / outbox producers set `unique_key` directly).
#[test]
fn default_options_preserve_envelope_unique_key_and_priority() {
    let mut envelope = JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({}));
    envelope.unique_key = Some("payment:reconcile:pay_1".into());
    envelope.priority = 7;
    envelope.enqueue_id = Some("idem-1".into());

    let merged = envelope.apply_options(&EnqueueOptions::default());
    assert_eq!(
        merged.unique_key.as_deref(),
        Some("payment:reconcile:pay_1")
    );
    assert_eq!(merged.priority, 7);
    assert_eq!(merged.enqueue_id.as_deref(), Some("idem-1"));
}

/// Plain `enqueue` is used by payment/outbox producers that carry the unique
/// key on the envelope. It must dedupe just like `enqueue_with`.
#[tokio::test]
async fn plain_enqueue_dedupes_envelope_unique_key() {
    let queue = MemoryJobQueue::new();
    let mut first = JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 1}));
    first.unique_key = Some("payment:settled:evt_1".into());
    queue.enqueue(first).await.unwrap();

    let mut second = JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 2}));
    second.unique_key = Some("payment:settled:evt_1".into());
    queue.enqueue(second).await.unwrap();

    assert_eq!(
        queue.len().await.unwrap(),
        1,
        "envelope unique_key must prevent a duplicate pending job"
    );
}

#[tokio::test]
async fn file_plain_enqueue_dedupes_envelope_unique_key() {
    let dir = std::env::temp_dir().join(format!(
        "forge_jobs_unique_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let queue = FileJobQueue::open(dir.join("queue.json")).expect("open");

    let mut first = JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 1}));
    first.unique_key = Some("payment:settled:evt_1".into());
    queue.enqueue(first).await.unwrap();
    let mut second = JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 2}));
    second.unique_key = Some("payment:settled:evt_1".into());
    queue.enqueue(second).await.unwrap();

    assert_eq!(queue.len().await.unwrap(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn repeated_unique_key_returns_existing_pending_id() {
    let queue = MemoryJobQueue::new();
    let first = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 1})),
            EnqueueOptions::new().unique_key("invoice:42"),
        )
        .await
        .expect("enqueue");
    assert!(first.is_enqueued());

    let second = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 2})),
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
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({})),
            EnqueueOptions::new().unique_key("once"),
        )
        .await
        .unwrap();
    let claimed = queue.dequeue().await.unwrap().expect("claim");
    assert_eq!(claimed.envelope.id, first.job_id());
    queue.complete(&claimed.claim).await.unwrap();

    let again = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"round": 2})),
            EnqueueOptions::new().unique_key("once"),
        )
        .await
        .unwrap();
    assert!(again.is_enqueued());
    assert_ne!(again.job_id(), first.job_id());
}

#[tokio::test]
async fn running_unique_job_blocks_new_pending() {
    let queue = MemoryJobQueue::new().with_lease(std::time::Duration::from_secs(30));
    let first = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({})),
            EnqueueOptions::new().unique_key("run"),
        )
        .await
        .unwrap();
    let _running = queue.dequeue().await.unwrap().expect("claim");

    let second = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 2})),
            EnqueueOptions::new().unique_key("run"),
        )
        .await
        .unwrap();
    match second {
        EnqueueResult::AlreadyPending { job_id } => assert_eq!(job_id, first.job_id()),
        other => panic!("expected AlreadyPending, got {other:?}"),
    }
    assert_eq!(queue.len().await.unwrap(), 1);
}

#[tokio::test]
async fn dedupe_running_blocks_second_enqueue() {
    let queue = MemoryJobQueue::new().with_lease(std::time::Duration::from_secs(30));
    let first = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({})),
            EnqueueOptions::new().unique_key("run"),
        )
        .await
        .unwrap();
    let _running = queue.dequeue().await.unwrap().expect("claim");

    let second = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 2})),
            EnqueueOptions::new().unique_key("run"),
        )
        .await
        .unwrap();
    match second {
        EnqueueResult::AlreadyPending { job_id } => assert_eq!(job_id, first.job_id()),
        other => panic!("expected AlreadyPending, got {other:?}"),
    }
}
