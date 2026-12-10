//! Role-aware process orchestration for API / Worker / Scheduler.

use axum::Router;
use forge_jobs::{JobEnvelope, JobQueue};
use forge_kernel::core::Cancellation;
use forge_kernel::module::ModuleApp;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_task::{JobAdminState, ScheduleStore, SharedJobAdmin};
use forge_web_axum::{record_domain_event, serve_with_shutdown, DOMAIN_JOB};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

/// Cancellation + join handle for each background role started by this process.
#[derive(Default)]
pub struct RoleRuntime {
    pub worker: Option<(Cancellation, JoinHandle<()>)>,
    pub outbox: Option<(Cancellation, JoinHandle<()>)>,
    pub scheduler: Option<(Cancellation, JoinHandle<()>)>,
    pub assistant_recovery: Option<(Cancellation, JoinHandle<()>)>,
    pub assistant_wake: Option<(Cancellation, JoinHandle<()>)>,
}

/// Outcome of [`RoleRuntime::shutdown`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ShutdownReport {
    pub joined: usize,
    pub timed_out: Vec<&'static str>,
}

impl RoleRuntime {
    /// Cancel every role token, then await each join handle within `grace`.
    pub async fn shutdown(&mut self, grace: Duration) -> ShutdownReport {
        if let Some((cancel, _)) = &self.worker {
            cancel.cancel();
        }
        if let Some((cancel, _)) = &self.outbox {
            cancel.cancel();
        }
        if let Some((cancel, _)) = &self.scheduler {
            cancel.cancel();
        }
        if let Some((cancel, _)) = &self.assistant_recovery {
            cancel.cancel();
        }
        if let Some((cancel, _)) = &self.assistant_wake {
            cancel.cancel();
        }

        let mut report = ShutdownReport::default();
        join_role(&mut report, "worker", self.worker.take(), grace).await;
        join_role(&mut report, "outbox", self.outbox.take(), grace).await;
        join_role(&mut report, "scheduler", self.scheduler.take(), grace).await;
        join_role(
            &mut report,
            "assistant_recovery",
            self.assistant_recovery.take(),
            grace,
        )
        .await;
        join_role(
            &mut report,
            "assistant_wake",
            self.assistant_wake.take(),
            grace,
        )
        .await;
        report
    }
}

async fn join_role(
    report: &mut ShutdownReport,
    name: &'static str,
    slot: Option<(Cancellation, JoinHandle<()>)>,
    grace: Duration,
) {
    let Some((_, handle)) = slot else {
        return;
    };
    match tokio::time::timeout(grace, handle).await {
        Ok(_) => report.joined += 1,
        Err(_) => report.timed_out.push(name),
    }
}

/// Start the transactional outbox relay when the role plan includes workers.
pub fn start_outbox_relay(
    plan: &RuntimeRolePlan,
    relay: forge_events::OutboxRelay<forge_events::PgOutboxStore, forge_events::EventDispatcher>,
    batch: usize,
    roles: &mut RoleRuntime,
) {
    if !plan.workers {
        tracing::info!("process role: outbox relay disabled");
        return;
    }
    let cancel = Cancellation::new();
    let cancel_loop = cancel.clone();
    let idle = Duration::from_secs(1);
    let handle = tokio::spawn(async move {
        relay.run_forever(batch, idle, cancel_loop).await;
    });
    roles.outbox = Some((cancel, handle));
    tracing::info!(batch, "process role: outbox relay started");
}

/// Start the cron scheduler loop when the role plan includes the scheduler.
pub fn start_scheduler(
    plan: &RuntimeRolePlan,
    job_queue: Arc<dyn JobQueue>,
    job_admin: SharedJobAdmin,
    roles: &mut RoleRuntime,
) {
    if !plan.scheduler {
        tracing::info!("process role: scheduler disabled");
        return;
    }

    let sched_cancel = Cancellation::new();
    let sched_cancel_loop = sched_cancel.clone();
    let handle = tokio::spawn(async move {
        let schedule_store = job_admin.schedules();
        let mut last_minute: Option<u64> = None;
        loop {
            if sched_cancel_loop.is_cancelled() {
                break;
            }
            let now = forge_auth::unix_now();
            let minute = now / 60;
            if last_minute != Some(minute) {
                if process_schedule_tick(
                    schedule_store.as_ref(),
                    job_queue.as_ref(),
                    &job_admin,
                    now,
                )
                .await
                {
                    last_minute = Some(minute);
                }
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
                _ = sched_cancel_loop.cancelled() => break,
            }
        }
    });
    roles.scheduler = Some((sched_cancel, handle));
    tracing::info!("process role: scheduler started");
}

/// Enqueue every schedule due in `now`'s UTC minute, at most once per
/// `(schedule, minute)` across replicas.
///
/// Returns `false` when a list/claim/enqueue step failed and the loop should
/// retry on its next tick instead of advancing `last_minute`. Invalid cron
/// expressions are recorded and skipped so one bad schedule cannot stall the
/// rest.
pub(crate) async fn process_schedule_tick(
    schedule_store: &dyn ScheduleStore,
    job_queue: &dyn JobQueue,
    job_admin: &JobAdminState,
    now: u64,
) -> bool {
    let minute = now / 60;
    let specs = match schedule_store.list().await {
        Ok(specs) => specs,
        Err(error) => {
            tracing::error!(error = %error, "scheduler list failed");
            job_admin.push_scheduler_failure("<list>", error);
            return false;
        }
    };

    let mut complete = true;
    for spec in specs {
        if !spec.enabled {
            continue;
        }
        let fires = match spec.matches_at(now) {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(schedule = %spec.id, error = %error, "cron match failed");
                job_admin.push_scheduler_failure(spec.id.clone(), error);
                continue;
            }
        };
        if !fires {
            continue;
        }
        match schedule_store.try_claim_fire(&spec.id, minute).await {
            Ok(true) => {
                if let Err(error) = job_queue
                    .enqueue(JobEnvelope::new(spec.job.clone(), spec.payload.clone()))
                    .await
                {
                    tracing::error!(
                        schedule = %spec.id,
                        error = %error,
                        "cron enqueue failed; releasing fire claim"
                    );
                    job_admin.push_scheduler_failure(
                        spec.id.clone(),
                        format!("enqueue failed: {error}"),
                    );
                    let _ = schedule_store.release_fire(&spec.id, minute).await;
                    complete = false;
                } else {
                    record_domain_event(DOMAIN_JOB, "scheduled");
                }
            }
            Ok(false) => {}
            Err(error) => {
                tracing::error!(schedule = %spec.id, error = %error, "cron fire claim failed");
                job_admin.push_scheduler_failure(spec.id.clone(), format!("claim failed: {error}"));
                complete = false;
            }
        }
    }

    // Keep the multi-replica fire ledger bounded (two hours is ample for
    // same-minute retries and clock skew).
    let before = minute.saturating_sub(120);
    if let Err(error) = schedule_store.prune_fires(before).await {
        tracing::warn!(error = %error, "cron fire ledger prune failed");
    }

    complete
}

/// Serve HTTP when enabled; otherwise wait for shutdown without binding a port.
pub async fn serve_http_or_idle(
    plan: &RuntimeRolePlan,
    addr: SocketAddr,
    router: Router,
    mut module_app: ModuleApp,
    mut roles: RoleRuntime,
    shutdown_signal: impl std::future::Future<Output = ()> + Send + 'static,
) {
    let shutdown = async move {
        shutdown_signal.await;
        tracing::info!("shutdown signal received");
        let report = roles.shutdown(Duration::from_secs(10)).await;
        tracing::info!(
            joined = report.joined,
            timed_out = ?report.timed_out,
            "role tasks joined"
        );
        match module_app
            .shutdown_with_timeout(Duration::from_secs(10))
            .await
        {
            Ok(report) => tracing::info!(
                released = report.released_resources,
                failed = ?report.failed_resources,
                "shutdown complete"
            ),
            Err(e) => tracing::error!(error = %e, "shutdown failed"),
        }
    };

    if plan.http {
        serve_with_shutdown(addr, router, shutdown)
            .await
            .expect("serve");
    } else {
        tracing::info!("process role: HTTP disabled (no bind on {addr})");
        let _router = router;
        shutdown.await;
    }
}

#[cfg(test)]
mod scheduler_tests {
    use super::*;
    use forge_jobs::{JobRegistry, MemoryJobQueue, ScheduleSpec};
    use forge_module_task::{MemoryScheduleStore, ScheduleFuture};
    use serde_json::json;
    use std::sync::Arc;

    fn schedule(id: &str, enabled: bool) -> ScheduleSpec {
        ScheduleSpec {
            id: id.into(),
            job: "demo.echo".into(),
            cron: "* * * * *".into(),
            payload: json!({}),
            enabled,
            timezone: "UTC".into(),
        }
    }

    #[tokio::test]
    async fn tick_enqueues_once_per_minute_across_ticks() {
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(MemoryScheduleStore::new());
        store.save(schedule("every-minute", true)).await.unwrap();
        let admin = JobAdminState::new(queue.clone(), Arc::new(JobRegistry::new()), store.clone());
        let now = 1_704_067_230; // arbitrary second inside one UTC minute

        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now).await);
        assert_eq!(queue.len().await.unwrap(), 1);

        // The same minute must not enqueue twice, even from another replica.
        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now + 10).await);
        assert_eq!(queue.len().await.unwrap(), 1);

        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now + 60).await);
        assert_eq!(queue.len().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn disabled_schedule_does_not_enqueue() {
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(MemoryScheduleStore::new());
        store.save(schedule("paused", false)).await.unwrap();
        let admin = JobAdminState::new(queue.clone(), Arc::new(JobRegistry::new()), store.clone());

        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, 1_704_067_230).await);
        assert_eq!(queue.len().await.unwrap(), 0);
    }

    struct FailingStore;

    impl ScheduleStore for FailingStore {
        fn list(&self) -> ScheduleFuture<'_, Vec<ScheduleSpec>> {
            Box::pin(async { Err("database unavailable".into()) })
        }

        fn get(&self, _id: String) -> ScheduleFuture<'_, Option<ScheduleSpec>> {
            Box::pin(async { Ok(None) })
        }

        fn save(&self, _spec: ScheduleSpec) -> ScheduleFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn delete(&self, _id: String) -> ScheduleFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn list_failure_is_visible_and_forces_retry() {
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(FailingStore);
        let admin = JobAdminState::new(queue.clone(), Arc::new(JobRegistry::new()), store.clone());

        assert!(
            !process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, 1_704_067_230).await,
            "a list failure must ask the loop to retry"
        );
        let failures = admin.scheduler_failures();
        let failures = failures.lock().expect("failures");
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].schedule_id, "<list>");
        assert!(failures[0].message.contains("database unavailable"));
    }
}
