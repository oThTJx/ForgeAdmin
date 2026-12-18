//! Role-aware process orchestration for API / Worker / Scheduler.

use axum::Router;
use forge_contracts::capability::TenantScope;
use forge_jobs::{EnqueueOptions, JobEnvelope, JobQueue, MisfirePolicy};
use forge_kernel::core::{Cancellation, TENANT_ATTR};
use forge_kernel::module::ModuleApp;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_task::{JobAdminState, ScheduleStore, SharedJobAdmin};
use forge_web_axum::{record_domain_event, serve_with_shutdown, DOMAIN_SCHEDULE};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

/// Cancellation + join handle for each background role started by this process.
#[derive(Default)]
pub struct RoleRuntime {
    pub worker: Option<(Cancellation, JoinHandle<()>)>,
    pub outbox: Option<(Cancellation, JoinHandle<()>)>,
    pub activation: Option<(Cancellation, JoinHandle<()>)>,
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
        if let Some((cancel, _)) = &self.activation {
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
        join_role(&mut report, "activation", self.activation.take(), grace).await;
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
        // The relay claims pending events for every tenant and hands each
        // envelope its own tenant scope; the claim itself is platform work.
        forge_kernel::core::with_tenant(forge_kernel::core::TenantContext::Global, async move {
            relay.run_forever(batch, idle, cancel_loop).await;
        })
        .await;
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
        // Schedules belong to every tenant; claiming one is platform work and
        // the enqueued job envelope carries the owning tenant.
        forge_kernel::core::with_tenant(forge_kernel::core::TenantContext::Global, async move {
            let schedule_store = job_admin.schedules();
            let mut last_minute: Option<u64> = None;
            loop {
                if sched_cancel_loop.is_cancelled() {
                    break;
                }
                let now = forge_auth::unix_now();
                let minute = now / 60;
                if last_minute != Some(minute)
                    && process_schedule_tick(
                        schedule_store.as_ref(),
                        job_queue.as_ref(),
                        &job_admin,
                        now,
                    )
                    .await
                {
                    last_minute = Some(minute);
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(15)) => {}
                    _ = sched_cancel_loop.cancelled() => break,
                }
            }
        })
        .await;
    });
    roles.scheduler = Some((sched_cancel, handle));
    tracing::info!("process role: scheduler started");
}

/// Claim due schedules and enqueue each `(schedule, fire_at)` once across
/// replicas. `next_fire_at` is advanced only after a successful enqueue.
///
/// Returns `false` when a claim/enqueue/advance step failed so the loop retries
/// on its next tick. Invalid cron expressions are recorded and deferred.
pub(crate) async fn process_schedule_tick(
    schedule_store: &dyn ScheduleStore,
    job_queue: &dyn JobQueue,
    job_admin: &JobAdminState,
    now: u64,
) -> bool {
    let due = match schedule_store.claim_due(now, 50).await {
        Ok(due) => due,
        Err(error) => {
            tracing::error!(error = %error, "scheduler claim failed");
            job_admin.push_scheduler_failure("<claim>", error);
            record_domain_event(DOMAIN_SCHEDULE, "error");
            return false;
        }
    };

    let mut complete = true;
    for due in due {
        let spec = due.spec;
        let fire_at = due.fire_at_unix;
        let next = match spec.next_occurrence(now) {
            Ok(Some(next)) => next,
            Ok(None) => {
                let error = "no next fire within 8 years".to_string();
                let _ = schedule_store
                    .mark_fired(&spec.id, &due.lease_token, fire_at, now.saturating_add(60))
                    .await;
                let _ = schedule_store.record_error(&spec.id, &error).await;
                tracing::error!(schedule_id = %spec.id, error = %error, "schedule has no next fire");
                job_admin.push_scheduler_failure(spec.id.clone(), error);
                record_domain_event(DOMAIN_SCHEDULE, "error");
                continue;
            }
            Err(error) => {
                let _ = schedule_store
                    .mark_fired(&spec.id, &due.lease_token, fire_at, now.saturating_add(60))
                    .await;
                let _ = schedule_store.record_error(&spec.id, &error).await;
                tracing::error!(schedule_id = %spec.id, error = %error, "schedule cron rejected");
                job_admin.push_scheduler_failure(spec.id.clone(), error);
                record_domain_event(DOMAIN_SCHEDULE, "error");
                continue;
            }
        };

        if spec.misfire_policy == MisfirePolicy::Skip && now.saturating_sub(fire_at) > 60 {
            if let Err(error) = schedule_store
                .mark_fired(&spec.id, &due.lease_token, fire_at, next)
                .await
            {
                job_admin.push_scheduler_failure(
                    spec.id.clone(),
                    format!("mark skipped failed: {error}"),
                );
                complete = false;
            } else {
                tracing::info!(schedule_id = %spec.id, fire_at, "misfire skipped");
                let _ = schedule_store
                    .record_error(&spec.id, "misfire skipped")
                    .await;
                record_domain_event(DOMAIN_SCHEDULE, "misfire_skipped");
            }
            continue;
        }

        // A schedule fires inside the tenant recorded on its saved principal
        // (ADR-031 §7). An invalid stored tenant fails the tick closed.
        let scheduled_tenant = spec
            .enqueued_by
            .as_ref()
            .and_then(|actor| actor.attrs.get(TENANT_ATTR))
            .map(String::as_str);
        let tenant = match TenantScope::from_raw(scheduled_tenant) {
            Ok(tenant) => tenant,
            Err(error) => {
                let _ = schedule_store
                    .mark_fired(&spec.id, &due.lease_token, fire_at, now.saturating_add(60))
                    .await;
                let _ = schedule_store.record_error(&spec.id, &error).await;
                tracing::error!(schedule_id = %spec.id, error = %error, "schedule tenant rejected");
                job_admin.push_scheduler_failure(spec.id.clone(), error);
                record_domain_event(DOMAIN_SCHEDULE, "error");
                complete = false;
                continue;
            }
        };

        let mut envelope = JobEnvelope::new(tenant, spec.job.clone(), spec.payload.clone());
        envelope.schedule_id = Some(spec.id.clone());
        envelope.enqueued_by = spec.enqueued_by.clone();
        let options = EnqueueOptions::new()
            .unique_key(format!("schedule:{}:{}", spec.id, fire_at))
            .priority(spec.priority);
        match job_queue.enqueue_with(envelope, options).await {
            Ok(_) => {
                if let Err(error) = schedule_store
                    .mark_fired(&spec.id, &due.lease_token, fire_at, next)
                    .await
                {
                    tracing::error!(schedule_id = %spec.id, error = %error, "schedule advance failed");
                    let _ = schedule_store.release_due(&spec.id, &due.lease_token).await;
                    let _ = schedule_store
                        .record_error(&spec.id, &format!("advance failed: {error}"))
                        .await;
                    job_admin.push_scheduler_failure(
                        spec.id.clone(),
                        format!("advance failed: {error}"),
                    );
                    complete = false;
                    record_domain_event(DOMAIN_SCHEDULE, "error");
                } else {
                    tracing::debug!(schedule_id = %spec.id, fire_at = %fire_at, "schedule fired");
                    record_domain_event(DOMAIN_SCHEDULE, "fired");
                }
            }
            Err(error) => {
                tracing::error!(schedule_id = %spec.id, error = %error, "cron enqueue failed");
                let _ = schedule_store.release_due(&spec.id, &due.lease_token).await;
                let _ = schedule_store
                    .record_error(&spec.id, &format!("enqueue failed: {error}"))
                    .await;
                job_admin
                    .push_scheduler_failure(spec.id.clone(), format!("enqueue failed: {error}"));
                complete = false;
                record_domain_event(DOMAIN_SCHEDULE, "error");
            }
        }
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
    use forge_jobs::{JobRegistry, MemoryJobQueue, MemoryJobRunStore, ScheduleSpec};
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
            priority: 0,
            misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
            next_fire_at_unix: None,
            last_fire_at_unix: None,
            last_error: None,
            enqueued_by: None,
        }
    }

    #[tokio::test]
    async fn tick_enqueues_once_per_minute_across_ticks() {
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(MemoryScheduleStore::new());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            / 60
            * 60;
        let mut spec = schedule("every-minute", true);
        spec.next_fire_at_unix = Some(now);
        store.save(spec).await.unwrap();
        let admin = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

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
        let admin = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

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

        fn claim_due(
            &self,
            _now: u64,
            _limit: usize,
        ) -> ScheduleFuture<'_, Vec<forge_module_task::DueSchedule>> {
            Box::pin(async { Err("database unavailable".into()) })
        }
    }

    #[tokio::test]
    async fn list_failure_is_visible_and_forces_retry() {
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(FailingStore);
        let admin = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

        assert!(
            !process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, 1_704_067_230).await,
            "a list failure must ask the loop to retry"
        );
        let failures = admin.scheduler_failures();
        let failures = failures.lock().expect("failures");
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].schedule_id, "<claim>");
        assert!(failures[0].message.contains("database unavailable"));
    }

    struct FailingOnceQueue {
        inner: MemoryJobQueue,
        failed: std::sync::atomic::AtomicBool,
    }

    impl JobQueue for FailingOnceQueue {
        fn enqueue(&self, envelope: JobEnvelope) -> forge_jobs::JobQueueFuture<'_, ()> {
            self.inner.enqueue(envelope)
        }

        fn dequeue(&self) -> forge_jobs::JobQueueFuture<'_, Option<forge_jobs::ClaimedJob>> {
            self.inner.dequeue()
        }

        fn len(&self) -> forge_jobs::JobQueueFuture<'_, usize> {
            self.inner.len()
        }

        fn enqueue_with(
            &self,
            envelope: JobEnvelope,
            options: EnqueueOptions,
        ) -> forge_jobs::JobQueueFuture<'_, forge_jobs::EnqueueResult> {
            Box::pin(async move {
                if !self.failed.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    return Err(forge_jobs::JobError::Message("enqueue unavailable".into()));
                }
                self.inner.enqueue_with(envelope, options).await
            })
        }
    }

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    fn due_spec(id: &str, next: u64, policy: MisfirePolicy) -> ScheduleSpec {
        let mut spec = schedule(id, true);
        spec.next_fire_at_unix = Some(next);
        spec.misfire_policy = policy;
        spec
    }

    #[tokio::test]
    async fn scheduler_down_for_three_minutes_catches_up_once() {
        let now = now_secs();
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(MemoryScheduleStore::new());
        store
            .save(due_spec("missed", now - 180, MisfirePolicy::CatchUpOnce))
            .await
            .unwrap();
        let admin = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now).await);
        assert_eq!(queue.len().await.unwrap(), 1);
        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now).await);
        assert_eq!(queue.len().await.unwrap(), 1, "catch-up fires once");
        let next = store.get("missed".into()).await.unwrap().unwrap();
        assert!(next.next_fire_at_unix.unwrap() > now);
    }

    #[tokio::test]
    async fn skip_policy_does_not_fire_overdue_schedule() {
        let now = now_secs();
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(MemoryScheduleStore::new());
        store
            .save(due_spec("skip", now - 180, MisfirePolicy::Skip))
            .await
            .unwrap();
        let admin = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now).await);
        assert_eq!(queue.len().await.unwrap(), 0);
        let saved = store.get("skip".into()).await.unwrap().unwrap();
        assert!(saved.next_fire_at_unix.unwrap() > now);
        assert_eq!(saved.last_error.as_deref(), Some("misfire skipped"));
    }

    #[tokio::test]
    async fn enqueue_failure_releases_claim_and_preserves_next_fire() {
        let now = now_secs();
        let queue = Arc::new(FailingOnceQueue {
            inner: MemoryJobQueue::new(),
            failed: std::sync::atomic::AtomicBool::new(false),
        });
        let queue_dyn: Arc<dyn JobQueue> = queue.clone();
        let store = Arc::new(MemoryScheduleStore::new());
        store
            .save(due_spec("retry", now, MisfirePolicy::CatchUpOnce))
            .await
            .unwrap();
        let admin = JobAdminState::new(
            queue_dyn.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

        assert!(!process_schedule_tick(store.as_ref(), queue_dyn.as_ref(), &admin, now).await);
        let saved = store.get("retry".into()).await.unwrap().unwrap();
        assert_eq!(saved.next_fire_at_unix, Some(now));
        assert!(process_schedule_tick(store.as_ref(), queue_dyn.as_ref(), &admin, now).await);
        assert_eq!(queue.len().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn invalid_cron_records_error_and_defers_by_one_minute() {
        let now = now_secs();
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(MemoryScheduleStore::new());
        let mut spec = schedule("bad", true);
        spec.cron = "not a cron".into();
        spec.next_fire_at_unix = Some(now);
        store.save(spec).await.unwrap();
        let admin = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now).await);
        assert_eq!(queue.len().await.unwrap(), 0);
        let saved = store.get("bad".into()).await.unwrap().unwrap();
        assert!(saved.next_fire_at_unix.unwrap() > now);
        assert!(saved.last_error.is_some());
    }

    #[tokio::test]
    async fn refire_prevention_when_next_after_is_current_minute() {
        let now = now_secs();
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store = Arc::new(MemoryScheduleStore::new());
        store
            .save(due_spec("refire", now, MisfirePolicy::CatchUpOnce))
            .await
            .unwrap();
        let admin = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now).await);
        assert_eq!(queue.len().await.unwrap(), 1);
        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin, now + 1).await);
        assert_eq!(
            queue.len().await.unwrap(),
            1,
            "next fire is strictly future"
        );
    }

    #[tokio::test]
    async fn two_replicas_do_not_claim_the_same_due_schedule() {
        let now = now_secs();
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let store: Arc<dyn ScheduleStore> = Arc::new(MemoryScheduleStore::new());
        store
            .save(due_spec("once", now, MisfirePolicy::CatchUpOnce))
            .await
            .unwrap();
        let replica_b = store.clone();
        let admin_a = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            store.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );
        let admin_b = JobAdminState::new(
            queue.clone(),
            Arc::new(JobRegistry::new()),
            replica_b.clone(),
            Arc::new(MemoryJobRunStore::new()),
        );

        assert!(process_schedule_tick(store.as_ref(), queue.as_ref(), &admin_a, now).await);
        assert!(process_schedule_tick(replica_b.as_ref(), queue.as_ref(), &admin_b, now).await);
        assert_eq!(queue.len().await.unwrap(), 1);
    }
}
