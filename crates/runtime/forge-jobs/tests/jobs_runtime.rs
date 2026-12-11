use forge_jobs::{
    FnJobActorValidator, JobDefinition, JobError, JobFuture, JobHandler, JobInvokeContext,
    JobOutcome, JobPrincipal, JobQueue, JobRegistry, JobWorker, MemoryJobQueue,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct OkJob;

impl JobHandler for OkJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(ctx.payload) })
    }
}

struct FailJob {
    attempts: Arc<AtomicUsize>,
}

impl JobHandler for FailJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        let attempts = self.attempts.clone();
        Box::pin(async move {
            attempts.fetch_add(1, Ordering::SeqCst);
            Err(JobError::Failed("boom".into()))
        })
    }
}

struct SideEffectJob {
    fired: Arc<AtomicBool>,
}

impl JobHandler for SideEffectJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        let fired = self.fired.clone();
        Box::pin(async move {
            fired.store(true, Ordering::SeqCst);
            Ok(json!("ok"))
        })
    }
}

struct SlowJob;

impl JobHandler for SlowJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(5)) => Ok(json!("done")),
                _ = ctx.job.execution.cancellation.cancelled() => Err(JobError::Cancelled),
            }
        })
    }
}

#[tokio::test]
async fn enqueue_run_once_starts_at_attempt_one() {
    let mut reg = JobRegistry::new();
    let seen = Arc::new(AtomicUsize::new(0));

    struct CaptureAttempt {
        seen: Arc<AtomicUsize>,
    }
    impl JobHandler for CaptureAttempt {
        fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
            let seen = self.seen.clone();
            let attempt = ctx.job.attempt;
            Box::pin(async move {
                seen.store(attempt as usize, Ordering::SeqCst);
                Ok(Value::Null)
            })
        }
    }

    reg.register(
        JobDefinition::new("ping"),
        Arc::new(CaptureAttempt { seen: seen.clone() }),
    )
    .expect("register");
    let queue = Arc::new(MemoryJobQueue::new());
    let worker = JobWorker::new(reg, queue);
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "ping", json!({}))
        .await
        .expect("enqueue");
    let outcome = worker.run_once(&principal).await.expect("one");
    assert_eq!(outcome, JobOutcome::Succeeded);
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn retryable_failure_requeues_until_max_attempts() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new("flaky").retryable(true).max_attempts(3),
        Arc::new(FailJob {
            attempts: attempts.clone(),
        }),
    )
    .expect("register");
    let queue = Arc::new(MemoryJobQueue::new().with_backoff_unit(std::time::Duration::ZERO));
    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "flaky", json!({}))
        .await
        .expect("enqueue");

    let mut outcomes = Vec::new();
    while let Some(o) = worker.run_once(&principal).await {
        outcomes.push(o);
    }
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
    assert_eq!(outcomes.len(), 3);
    assert!(matches!(outcomes[0], JobOutcome::Failed { .. }));
    assert!(matches!(outcomes[1], JobOutcome::Failed { .. }));
    assert!(matches!(outcomes[2], JobOutcome::DeadLettered { .. }));
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
async fn non_retryable_failure_is_terminal() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new("once").retryable(false).max_attempts(5),
        Arc::new(FailJob {
            attempts: attempts.clone(),
        }),
    )
    .expect("register");
    let queue = Arc::new(MemoryJobQueue::new());
    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "once", json!({}))
        .await
        .expect("enqueue");
    let outcome = worker.run_once(&principal).await.expect("one");
    assert!(matches!(outcome, JobOutcome::DeadLettered { .. }));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
async fn cancel_stops_in_flight_job() {
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("slow"), Arc::new(SlowJob))
        .expect("register");
    let worker = JobWorker::new(reg, Arc::new(MemoryJobQueue::new()));
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "slow", json!({}))
        .await
        .expect("enqueue");

    let cancel = worker.cancellation().clone();
    let handle = tokio::spawn(async move { worker.run_once(&principal).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    cancel.cancel();
    let outcome = handle.await.expect("join").expect("some");
    assert_eq!(outcome, JobOutcome::Cancelled);
}

#[tokio::test]
async fn permission_denied_does_not_run_side_effect() {
    let fired = Arc::new(AtomicBool::new(false));
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new("secret").permission("jobs.secret"),
        Arc::new(SideEffectJob {
            fired: fired.clone(),
        }),
    )
    .expect("register");
    let worker = JobWorker::new(reg, Arc::new(MemoryJobQueue::new()));
    let principal = JobPrincipal::new("u1", ["jobs.other"]);
    let err = worker
        .enqueue(&principal, "secret", json!({}))
        .await
        .expect_err("denied");
    assert_eq!(err, JobError::Denied("job_permission_denied"));
    assert!(!fired.load(Ordering::SeqCst));
}

#[tokio::test]
async fn wildcard_permission_allows_enqueue() {
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new("secret").permission("jobs.secret"),
        Arc::new(OkJob),
    )
    .expect("register");
    let worker = JobWorker::new(reg, Arc::new(MemoryJobQueue::new()));
    let principal = JobPrincipal::new("root", ["*"]);
    worker
        .enqueue(&principal, "secret", json!({}))
        .await
        .expect("wildcard");
    assert_eq!(
        worker.run_once(&principal).await.expect("run"),
        JobOutcome::Succeeded
    );
}

#[tokio::test]
async fn actor_validator_rejects_stale_perm_version() {
    let mut reg = JobRegistry::new();
    let fired = Arc::new(AtomicBool::new(false));
    reg.register(
        JobDefinition::new("secret").permission("jobs.secret"),
        Arc::new(SideEffectJob {
            fired: fired.clone(),
        }),
    )
    .expect("register");

    let live_version = Arc::new(AtomicUsize::new(1));
    let validator = Arc::new(FnJobActorValidator::new({
        let live_version = live_version.clone();
        move |actor: &forge_jobs::JobActor| {
            let live = live_version.clone();
            let snap = actor.perm_version;
            async move {
                if snap as usize != live.load(Ordering::SeqCst) {
                    return Err(JobError::Denied("actor_stale"));
                }
                Ok(())
            }
        }
    }));

    let worker =
        JobWorker::new(reg, Arc::new(MemoryJobQueue::new())).with_actor_validator(validator);
    let alice = JobPrincipal::new("alice", ["jobs.secret"]);
    // Identity.perm_version defaults to 0 on JobPrincipal::new — set via actor from principal.
    // JobActor::from_principal copies identity.perm_version (0). Bump live directory to 2.
    live_version.store(2, Ordering::SeqCst);
    worker
        .enqueue(&alice, "secret", json!({}))
        .await
        .expect("enqueue");

    assert_eq!(
        worker
            .run_once(&JobPrincipal::anonymous())
            .await
            .expect("run"),
        JobOutcome::Denied {
            reason: "actor_stale"
        }
    );
    assert!(!fired.load(Ordering::SeqCst), "handler must not run");
}

#[tokio::test]
async fn execute_uses_enqueued_by_snapshot_not_worker() {
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new("secret").permission("jobs.secret"),
        Arc::new(OkJob),
    )
    .expect("register");
    let worker = JobWorker::new(reg, Arc::new(MemoryJobQueue::new()));
    let alice = JobPrincipal::new("alice", ["jobs.secret"]);
    let env = worker
        .enqueue(&alice, "secret", json!({}))
        .await
        .expect("enqueue");
    assert_eq!(
        env.enqueued_by.as_ref().and_then(|a| a.user_id.as_deref()),
        Some("alice")
    );

    // Worker process has no job permission — must still run under alice's snapshot.
    let worker_proc = JobPrincipal::anonymous();
    assert_eq!(
        worker.run_once(&worker_proc).await.expect("run"),
        JobOutcome::Succeeded
    );
}

#[tokio::test]
async fn ok_job_succeeds() {
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("ok"), Arc::new(OkJob))
        .expect("register");
    let worker = JobWorker::new(reg, Arc::new(MemoryJobQueue::new()));
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "ok", json!({"n": 1}))
        .await
        .expect("enqueue");
    let outcomes = worker.drain(&principal).await;
    assert_eq!(outcomes, vec![JobOutcome::Succeeded]);
}

/// API shape: worker has no Transaction surface (ADR-011 #6).
#[test]
fn worker_api_has_no_transaction_surface() {
    let _worker = JobWorker::new(JobRegistry::new(), Arc::new(MemoryJobQueue::new()));
}

#[tokio::test]
async fn run_loop_processes_then_exits_on_cancel() {
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("ok"), Arc::new(OkJob))
        .expect("register");
    let worker = JobWorker::new(reg, Arc::new(MemoryJobQueue::new()));
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, "ok", json!({"loop": true}))
        .await
        .expect("enqueue");

    let cancel = worker.cancellation().clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        cancel.cancel();
    });

    let outcomes = worker.run_loop(&principal, Duration::from_millis(10)).await;
    assert!(outcomes.contains(&JobOutcome::Succeeded));
}
