//! Lease-lost handling: fencing, transient renew retry, and forced abort.

use forge_jobs::{
    Claim, ClaimedJob, JobDefinition, JobEnvelope, JobError, JobFuture, JobHandler,
    JobInvokeContext, JobOutcome, JobPrincipal, JobQueue, JobQueueFuture, JobRegistry, JobWorker,
    MemoryJobQueue,
};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Delegates claims but never renews, so the underlying lease expires.
struct NoRenewQueue {
    inner: MemoryJobQueue,
}

impl JobQueue for NoRenewQueue {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()> {
        self.inner.enqueue(envelope)
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>> {
        self.inner.dequeue()
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        self.inner.len()
    }

    fn complete<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        self.inner.complete(claim)
    }

    fn abandon<'a>(&'a self, claim: Claim, retry: bool, error: &'a str) -> JobQueueFuture<'a, ()> {
        self.inner.abandon(claim, retry, error)
    }
}

struct TransientRenewQueue {
    inner: MemoryJobQueue,
    failures_left: AtomicUsize,
}

impl JobQueue for TransientRenewQueue {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()> {
        self.inner.enqueue(envelope)
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>> {
        self.inner.dequeue()
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        self.inner.len()
    }

    fn renew<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            if self.failures_left.load(Ordering::SeqCst) > 0 {
                self.failures_left.fetch_sub(1, Ordering::SeqCst);
                return Err(JobError::Message("db unavailable".into()));
            }
            self.inner.renew(claim).await
        })
    }

    fn complete<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        self.inner.complete(claim)
    }

    fn abandon<'a>(&'a self, claim: Claim, retry: bool, error: &'a str) -> JobQueueFuture<'a, ()> {
        self.inner.abandon(claim, retry, error)
    }

    fn lease_duration(&self) -> Duration {
        self.inner.lease_duration()
    }
}

struct LostRenewQueue {
    inner: MemoryJobQueue,
}

impl JobQueue for LostRenewQueue {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()> {
        self.inner.enqueue(envelope)
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>> {
        self.inner.dequeue()
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        self.inner.len()
    }

    fn renew<'a>(&'a self, _claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async { Err(JobError::LeaseLost) })
    }

    fn complete<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        self.inner.complete(claim)
    }

    fn abandon<'a>(&'a self, claim: Claim, retry: bool, error: &'a str) -> JobQueueFuture<'a, ()> {
        self.inner.abandon(claim, retry, error)
    }

    fn lease_duration(&self) -> Duration {
        self.inner.lease_duration()
    }
}

struct SlowJob;

impl JobHandler for SlowJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            Ok(json!(null))
        })
    }
}

struct IgnoreCancellation;

impl JobHandler for IgnoreCancellation {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok(json!(null))
        })
    }
}

#[tokio::test]
async fn complete_after_reclaim_is_reported_as_lease_lost() {
    let queue = Arc::new(NoRenewQueue {
        inner: MemoryJobQueue::new().with_lease(Duration::from_millis(40)),
    });
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("slow"), Arc::new(SlowJob))
        .expect("register");
    let worker = Arc::new(JobWorker::new(reg, queue.clone()));
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "slow", json!({}))
        .await
        .expect("enqueue");

    let running = {
        let worker = worker.clone();
        let principal = principal.clone();
        tokio::spawn(async move { worker.run_once(&principal).await })
    };
    tokio::time::sleep(Duration::from_millis(60)).await;
    let second = queue.dequeue().await.unwrap().expect("reclaim");
    assert!(second.deliveries >= 2);

    let outcome = running.await.unwrap().expect("outcome");
    assert_eq!(outcome, JobOutcome::LeaseLost);
    assert_eq!(queue.len().await.unwrap(), 1, "second claim remains");
}

#[tokio::test]
async fn transient_renew_error_does_not_abort_before_lease_deadline() {
    let queue = Arc::new(TransientRenewQueue {
        inner: MemoryJobQueue::new().with_lease(Duration::from_millis(300)),
        failures_left: AtomicUsize::new(2),
    });
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("slow"), Arc::new(SlowJob))
        .expect("register");

    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "slow", json!({}))
        .await
        .expect("enqueue");
    let outcome = worker.run_once(&principal).await.expect("outcome");

    assert_eq!(outcome, JobOutcome::Succeeded);
    assert_eq!(queue.failures_left.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn heartbeat_failure_aborts_a_handler_that_ignores_cancellation() {
    let queue = Arc::new(LostRenewQueue {
        inner: MemoryJobQueue::new().with_lease(Duration::from_millis(40)),
    });
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("stuck"), Arc::new(IgnoreCancellation))
        .expect("register");
    let worker = JobWorker::new(reg, queue);
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "stuck", json!({}))
        .await
        .expect("enqueue");

    let outcome = tokio::time::timeout(Duration::from_secs(2), worker.run_once(&principal))
        .await
        .expect("lease loss must abort promptly")
        .expect("outcome");

    assert_eq!(outcome, JobOutcome::LeaseLost);
}
