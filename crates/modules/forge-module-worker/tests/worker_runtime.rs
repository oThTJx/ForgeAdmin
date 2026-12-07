//! Worker contribution lifecycle (Plan 4B).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use forge_jobs::{
    JobDefinition, JobError, JobFuture, JobHandler, JobHandlerContribution, JobInvokeContext,
    JobPrincipal, JobQueue, JobQueueFuture, JobRegistry, JobWorker, MemoryJobQueue,
};
use forge_kernel::module::ModuleAppBuilder;
use forge_module_worker::{WorkerModule, ECHO_JOB_NAME};
use serde_json::json;

struct CountingQueue {
    claims: AtomicUsize,
    inner: MemoryJobQueue,
}

impl CountingQueue {
    fn new() -> Self {
        Self {
            claims: AtomicUsize::new(0),
            inner: MemoryJobQueue::new(),
        }
    }
}

impl JobQueue for CountingQueue {
    fn enqueue(&self, envelope: forge_jobs::JobEnvelope) -> JobQueueFuture<'_, ()> {
        self.inner.enqueue(envelope)
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<forge_jobs::JobEnvelope>> {
        self.claims.fetch_add(1, Ordering::SeqCst);
        self.inner.dequeue()
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        self.inner.len()
    }
}

#[tokio::test]
async fn worker_module_installs_demo_echo_once() {
    let mut app = ModuleAppBuilder::new()
        .module(WorkerModule)
        .build()
        .expect("build");
    app.start().await.expect("start");
    let contrib = app
        .contributions_mut()
        .take::<JobHandlerContribution>()
        .expect("job handlers");
    assert_eq!(contrib.entries.len(), 1);
    assert_eq!(contrib.entries[0].definition.name, ECHO_JOB_NAME);
}

#[tokio::test]
async fn idle_worker_does_not_busy_loop() {
    let queue = Arc::new(CountingQueue::new());
    let queue_dyn: Arc<dyn JobQueue> = queue.clone();
    let registry = JobRegistry::new();
    let worker = JobWorker::new(registry, queue_dyn);
    let cancel = worker.cancellation().clone();
    let handle = tokio::spawn(async move {
        worker
            .run_forever(&JobPrincipal::anonymous(), Duration::from_millis(40))
            .await;
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
    let claims = queue.claims.load(Ordering::SeqCst);
    assert!(
        claims > 0 && claims < 20,
        "expected bounded idle claims, got {claims}"
    );
}

#[tokio::test]
async fn cancellation_joins_without_handler_side_effects() {
    struct Boom;
    impl JobHandler for Boom {
        fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
            Box::pin(async { Err(JobError::Denied("must not run")) })
        }
    }

    let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
    let mut registry = JobRegistry::new();
    registry
        .register(JobDefinition::new("boom"), Arc::new(Boom))
        .expect("register boom");
    let worker = JobWorker::new(registry, queue);
    let cancel = worker.cancellation().clone();
    let handle = tokio::spawn(async move {
        worker
            .run_forever(&JobPrincipal::anonymous(), Duration::from_millis(10))
            .await;
    });
    cancel.cancel();
    let joined = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("join");
    assert!(joined.is_ok());
}

#[tokio::test]
async fn contributed_handler_runs_exactly_once() {
    struct Count(Arc<AtomicUsize>);
    impl JobHandler for Count {
        fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
            let hits = Arc::clone(&self.0);
            Box::pin(async move {
                hits.fetch_add(1, Ordering::SeqCst);
                Ok(json!(null))
            })
        }
    }

    let hits = Arc::new(AtomicUsize::new(0));
    let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
    let mut registry = JobRegistry::new();
    registry
        .register(
            JobDefinition::new("count"),
            Arc::new(Count(Arc::clone(&hits))),
        )
        .expect("register count");
    queue
        .enqueue(forge_jobs::JobEnvelope::new("count", json!({})))
        .await
        .expect("enqueue");

    let worker = JobWorker::new(registry, queue);
    let cancel = worker.cancellation().clone();
    let handle = tokio::spawn(async move {
        worker
            .run_forever(&JobPrincipal::anonymous(), Duration::from_millis(10))
            .await;
    });
    for _ in 0..50 {
        if hits.load(Ordering::SeqCst) >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
