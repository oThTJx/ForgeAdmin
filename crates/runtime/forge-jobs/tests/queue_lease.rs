//! Leased claim + backoff semantics for Memory/File queues.

use forge_jobs::{
    FileJobQueue, JobDefinition, JobEnvelope, JobFuture, JobHandler, JobInvokeContext, JobOutcome,
    JobPrincipal, JobQueue, JobRegistry, JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn env() -> JobEnvelope {
    JobEnvelope::new("demo", json!({"x": 1}))
}

#[tokio::test]
async fn memory_lease_prevents_double_claim_and_reclaims() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_millis(50));
    let job = env();
    queue.enqueue(job.clone()).await.unwrap();

    let first = queue.dequeue().await.unwrap().expect("first claim");
    assert_eq!(first.id, job.id);
    assert!(
        queue.dequeue().await.unwrap().is_none(),
        "leased job must not be claimed twice"
    );

    tokio::time::sleep(Duration::from_millis(70)).await;
    let second = queue.dequeue().await.unwrap().expect("lease reclaim");
    assert_eq!(second.id, job.id);

    queue.complete(&job.id).await.unwrap();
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
        assert_eq!(claimed.id, job.id);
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
    assert_eq!(reclaimed.id, job.id);
    reopened.complete(&job.id).await.unwrap();
    assert_eq!(reopened.len().await.unwrap(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn retry_waits_for_exponential_backoff() {
    let queue = MemoryJobQueue::new().with_backoff_unit(Duration::from_millis(50));
    let job = env();
    queue.enqueue(job.clone()).await.unwrap();

    let claimed = queue.dequeue().await.unwrap().expect("claim");
    queue
        .abandon(claimed.next_attempt(), true, "boom")
        .await
        .unwrap();

    assert!(
        queue.dequeue().await.unwrap().is_none(),
        "retry must wait for backoff"
    );

    tokio::time::sleep(Duration::from_millis(150)).await;
    let retried = queue.dequeue().await.unwrap().expect("retry ready");
    assert_eq!(retried.id, job.id);
    assert_eq!(retried.attempt, 2);
    queue.complete(&job.id).await.unwrap();
}

#[tokio::test]
async fn renew_extends_an_expired_lease() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_millis(50));
    let job = env();
    queue.enqueue(job.clone()).await.unwrap();
    queue.dequeue().await.unwrap().expect("claim");

    tokio::time::sleep(Duration::from_millis(70)).await;
    queue.renew(&job.id).await.expect("renew");
    assert!(
        queue.dequeue().await.unwrap().is_none(),
        "renew must push the lease deadline out"
    );
    queue.complete(&job.id).await.unwrap();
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
            .with_lease(Duration::from_millis(60));
        queue.enqueue(job.clone()).await.unwrap();
        queue.dequeue().await.unwrap().expect("claim");
        tokio::time::sleep(Duration::from_millis(80)).await;
        queue.renew(&job.id).await.expect("renew");
    }

    let reopened = FileJobQueue::open(&path)
        .unwrap()
        .with_lease(Duration::from_millis(60));
    assert!(
        reopened.dequeue().await.unwrap().is_none(),
        "renewed lease must survive reopen"
    );
    reopened.complete(&job.id).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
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
