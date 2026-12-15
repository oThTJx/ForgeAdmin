//! Leased claim + fencing + backoff semantics for Memory/File queues.

use forge_jobs::{
    EnqueueOptions, EnqueueResult, FileJobQueue, JobDefinition, JobEnvelope, JobError, JobFuture,
    JobHandler, JobInvokeContext, JobOutcome, JobPrincipal, JobQueue, JobRegistry, JobWorker,
    MemoryJobQueue,
};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn env() -> JobEnvelope {
    JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"x": 1}))
}

#[tokio::test]
async fn memory_lease_prevents_double_claim_and_reclaims() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_millis(50));
    let job = env();
    queue.enqueue(job.clone()).await.unwrap();

    let first = queue.dequeue().await.unwrap().expect("first claim");
    assert_eq!(first.envelope.id, job.id);
    assert_eq!(first.deliveries, 1);
    assert!(
        queue.dequeue().await.unwrap().is_none(),
        "leased job must not be claimed twice"
    );

    tokio::time::sleep(Duration::from_millis(70)).await;
    let second = queue.dequeue().await.unwrap().expect("lease reclaim");
    assert_eq!(second.envelope.id, job.id);
    assert_eq!(second.deliveries, 2);
    assert_ne!(first.claim.lease_token, second.claim.lease_token);

    queue.complete(&second.claim).await.unwrap();
    assert!(queue.dequeue().await.unwrap().is_none());
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
async fn file_lease_survives_reopen_and_then_reclaims() {
    let dir = std::env::temp_dir().join(format!(
        "forge_jobs_lease_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("queue.json");
    let job = env();

    {
        let queue = FileJobQueue::open(&path)
            .unwrap()
            .with_lease(Duration::from_millis(60));
        queue.enqueue(job.clone()).await.unwrap();
        let claimed = queue.dequeue().await.unwrap().expect("claim");
        assert_eq!(claimed.envelope.id, job.id);
        assert_eq!(claimed.deliveries, 1);
    }

    let reopened = FileJobQueue::open(&path)
        .unwrap()
        .with_lease(Duration::from_millis(60));
    assert!(
        reopened.dequeue().await.unwrap().is_none(),
        "lease must survive a restart"
    );

    tokio::time::sleep(Duration::from_millis(80)).await;
    let reclaimed = reopened.dequeue().await.unwrap().expect("reclaimed");
    assert_eq!(reclaimed.envelope.id, job.id);
    assert_eq!(reclaimed.deliveries, 2);
    reopened.complete(&reclaimed.claim).await.unwrap();
    assert_eq!(reopened.len().await.unwrap(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn retry_waits_for_exponential_backoff() {
    let queue = MemoryJobQueue::new().with_backoff_unit(Duration::from_millis(50));
    let job = env();
    queue.enqueue(job.clone()).await.unwrap();

    let claimed = queue.dequeue().await.unwrap().expect("claim");
    queue.abandon(claimed.claim, true, "boom").await.unwrap();

    assert!(
        queue.dequeue().await.unwrap().is_none(),
        "retry must wait for backoff"
    );

    tokio::time::sleep(Duration::from_millis(150)).await;
    let retried = queue.dequeue().await.unwrap().expect("retry ready");
    assert_eq!(retried.envelope.id, job.id);
    assert_eq!(retried.envelope.attempt, 2);
    assert_eq!(retried.deliveries, 2);
    queue.complete(&retried.claim).await.unwrap();
}

#[tokio::test]
async fn renew_extends_a_live_lease() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_millis(200));
    let job = env();
    queue.enqueue(job.clone()).await.unwrap();
    let claimed = queue.dequeue().await.unwrap().expect("claim");

    tokio::time::sleep(Duration::from_millis(50)).await;
    queue.renew(&claimed.claim).await.expect("renew");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        queue.dequeue().await.unwrap().is_none(),
        "renew must push the lease deadline out"
    );
    queue.complete(&claimed.claim).await.unwrap();
}

#[tokio::test]
async fn renew_rejects_an_expired_lease() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_millis(30));
    queue.enqueue(env()).await.unwrap();
    let claimed = queue.dequeue().await.unwrap().expect("claim");

    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(matches!(
        queue.renew(&claimed.claim).await,
        Err(JobError::LeaseLost)
    ));
}

#[tokio::test]
async fn file_renew_is_persisted_across_reopen() {
    let dir = std::env::temp_dir().join(format!(
        "forge_jobs_renew_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("queue.json");
    let job = env();

    {
        let queue = FileJobQueue::open(&path)
            .unwrap()
            .with_lease(Duration::from_millis(200));
        queue.enqueue(job.clone()).await.unwrap();
        let claimed = queue.dequeue().await.unwrap().expect("claim");
        tokio::time::sleep(Duration::from_millis(50)).await;
        queue.renew(&claimed.claim).await.expect("renew");
    }

    let reopened = FileJobQueue::open(&path)
        .unwrap()
        .with_lease(Duration::from_millis(200));
    assert!(
        reopened.dequeue().await.unwrap().is_none(),
        "renewed lease must survive reopen"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dequeue_increments_deliveries_and_returns_a_token() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let queue = MemoryJobQueue::new();
        let mut envelope = env();
        envelope.deliveries = 7;
        queue.enqueue(envelope).await.unwrap();

        let claimed = queue.dequeue().await.unwrap().expect("claim");
        assert_eq!(claimed.deliveries, 1);
        assert_eq!(claimed.envelope.deliveries, 1);
        assert!(!claimed.claim.lease_token.is_empty());
        assert_eq!(queue.len().await.unwrap(), 1);
        assert_eq!(queue.stats().await.unwrap().running, 1);
    });
}

#[tokio::test]
async fn file_enqueue_resets_a_forged_delivery_count() {
    let path = std::env::temp_dir().join(format!(
        "forge_jobs_file_deliveries_{}.json",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let queue = FileJobQueue::open(&path).unwrap();
    let mut envelope = env();
    envelope.deliveries = 7;
    queue.enqueue(envelope).await.unwrap();

    let claimed = queue.dequeue().await.unwrap().expect("claim");
    assert_eq!(claimed.deliveries, 1);
    assert_eq!(claimed.envelope.deliveries, 1);
    queue.complete(&claimed.claim).await.unwrap();
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn stale_complete_returns_lease_lost() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_millis(30));
    queue.enqueue(env()).await.unwrap();
    let first = queue.dequeue().await.unwrap().expect("first");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let second = queue.dequeue().await.unwrap().expect("second");

    assert!(matches!(
        queue.complete(&first.claim).await,
        Err(JobError::LeaseLost)
    ));
    queue
        .complete(&second.claim)
        .await
        .expect("owner completes");
}

#[tokio::test]
async fn stale_abandon_returns_lease_lost() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_millis(30));
    queue.enqueue(env()).await.unwrap();
    let first = queue.dequeue().await.unwrap().expect("first");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let second = queue.dequeue().await.unwrap().expect("second");

    assert!(matches!(
        queue.abandon(first.claim, false, "stale").await,
        Err(JobError::LeaseLost)
    ));
    queue
        .complete(&second.claim)
        .await
        .expect("owner completes");
}

#[tokio::test]
async fn stale_renew_returns_lease_lost() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_millis(30));
    queue.enqueue(env()).await.unwrap();
    let first = queue.dequeue().await.unwrap().expect("first");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let second = queue.dequeue().await.unwrap().expect("second");

    assert!(matches!(
        queue.renew(&first.claim).await,
        Err(JobError::LeaseLost)
    ));
    queue.renew(&second.claim).await.expect("owner renews");
}

#[tokio::test]
async fn abandon_retries_with_a_new_lease_token() {
    let queue = MemoryJobQueue::new().with_backoff_unit(Duration::from_millis(1));
    queue.enqueue(env()).await.unwrap();
    let first = queue.dequeue().await.unwrap().expect("first");
    queue
        .abandon(first.claim.clone(), true, "boom")
        .await
        .unwrap();

    tokio::time::sleep(Duration::from_millis(5)).await;
    let second = queue.dequeue().await.unwrap().expect("retry");
    assert_ne!(first.claim.lease_token, second.claim.lease_token);
    assert_eq!(second.envelope.attempt, 2);
    queue.complete(&second.claim).await.unwrap();
}

#[tokio::test]
async fn reenqueue_of_active_id_is_deduped_and_does_not_steal_the_claim() {
    let queue = MemoryJobQueue::new();
    let mut envelope = env();
    envelope.id = "same-id".into();
    queue.enqueue(envelope.clone()).await.unwrap();
    let claimed = queue.dequeue().await.unwrap().expect("claim");

    let second = queue
        .enqueue_with(envelope, EnqueueOptions::new())
        .await
        .unwrap();
    assert!(matches!(second, EnqueueResult::AlreadyPending { .. }));
    queue
        .complete(&claimed.claim)
        .await
        .expect("original owner");
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
async fn enqueue_with_unique_key_blocks_a_running_job() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_secs(30));
    queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({})),
            EnqueueOptions::new().unique_key("active"),
        )
        .await
        .unwrap();
    let first = queue.dequeue().await.unwrap().expect("claim");

    let second = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 2})),
            EnqueueOptions::new().unique_key("active"),
        )
        .await
        .unwrap();
    match second {
        EnqueueResult::AlreadyPending { job_id } => {
            assert_eq!(job_id, first.envelope.id)
        }
        other => panic!("expected AlreadyPending, got {other:?}"),
    }
    queue.complete(&first.claim).await.unwrap();
}

struct SlowJob;

impl JobHandler for SlowJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            Ok(json!({"ok": true}))
        })
    }
}

#[tokio::test]
async fn worker_renews_lease_while_a_long_handler_runs() {
    let queue = Arc::new(MemoryJobQueue::new().with_lease(Duration::from_millis(80)));
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("slow"), Arc::new(SlowJob))
        .expect("register");
    let worker = Arc::new(JobWorker::new(reg, queue.clone()));
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "slow", json!({}))
        .await
        .expect("enqueue");

    let worker2 = worker.clone();
    let principal2 = principal.clone();
    let running = tokio::spawn(async move { worker2.run_once(&principal2).await });

    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        queue.dequeue().await.unwrap().is_none(),
        "heartbeat must keep the lease alive past 80ms"
    );

    let outcome = running.await.unwrap().expect("run");
    assert_eq!(outcome, JobOutcome::Succeeded);
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
async fn requeue_dead_letter_does_not_drop_it_when_the_id_is_active() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_secs(5));
    let envelope = env();
    queue.enqueue(envelope.clone()).await.unwrap();
    let claim = queue.dequeue().await.unwrap().expect("claim");
    queue.abandon(claim.claim, false, "boom").await.unwrap();
    assert_eq!(queue.dead_letters().len(), 1);

    let mut active = JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({}));
    active.id = envelope.id.clone();
    queue.enqueue(active).await.unwrap();
    let _held = queue.dequeue().await.unwrap().expect("active claim");

    let error = queue
        .requeue_dead_letter(&envelope.id)
        .await
        .expect_err("active id must block requeue");
    assert!(error.to_string().contains("already active"));
    assert_eq!(queue.dead_letters().len(), 1, "dead letter must be kept");
    assert_eq!(queue.len().await.unwrap(), 1);
}
