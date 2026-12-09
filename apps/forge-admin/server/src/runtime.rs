//! Role-aware process orchestration for API / Worker / Scheduler.

use axum::Router;
use forge_auth::DirectoryJobActorValidator;
use forge_jobs::{JobEnvelope, JobPrincipal, JobQueue, JobRegistry, JobWorker};
use forge_kernel::core::Cancellation;
use forge_kernel::module::ModuleApp;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_system::SharedUsers;
use forge_module_task::{PgScheduleStore, ScheduleStore, SharedJobAdmin};
use forge_web_axum::serve_with_shutdown;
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

/// Start the in-process job worker when the role plan includes workers.
pub fn start_worker(
    plan: &RuntimeRolePlan,
    registry: Arc<JobRegistry>,
    job_queue: Arc<dyn JobQueue>,
    users: SharedUsers,
    roles: &mut RoleRuntime,
    idle: Duration,
) {
    if !plan.workers {
        tracing::info!("process role: workers disabled");
        return;
    }

    let worker = JobWorker::new((*registry).clone(), job_queue)
        .with_actor_validator(DirectoryJobActorValidator::shared(users));
    let worker_cancel = worker.cancellation().clone();
    let handle = tokio::spawn(async move {
        let system = JobPrincipal {
            permissions: vec!["*".into()],
            ..Default::default()
        };
        worker.run_forever(&system, idle).await;
    });
    roles.worker = Some((worker_cancel, handle));
    tracing::info!(
        idle_ms = idle.as_millis() as u64,
        "process role: worker started"
    );
}

/// Start the cron scheduler loop when the role plan includes the scheduler.
pub fn start_scheduler(
    plan: &RuntimeRolePlan,
    schedule_store: Arc<PgScheduleStore>,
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
        let mut last_minute: Option<u64> = None;
        loop {
            if sched_cancel_loop.is_cancelled() {
                break;
            }
            let now = forge_auth::unix_now();
            let minute = now / 60;
            if last_minute != Some(minute) {
                last_minute = Some(minute);
                for spec in schedule_store.list().await.unwrap_or_default() {
                    if !spec.enabled {
                        continue;
                    }
                    let fires = match spec.matches_at(now) {
                        Ok(v) => v,
                        Err(e) => {
                            tracing::warn!(schedule = %spec.id, error = %e, "cron match failed");
                            job_admin.push_scheduler_failure(spec.id.clone(), e);
                            continue;
                        }
                    };
                    if !fires {
                        continue;
                    }
                    match schedule_store.try_claim_fire(&spec.id, minute).await {
                        Ok(true) => {
                            if let Err(e) = job_queue
                                .enqueue(JobEnvelope::new(spec.job.clone(), spec.payload.clone()))
                                .await
                            {
                                let msg = format!("enqueue failed: {e}");
                                tracing::warn!(schedule = %spec.id, error = %e, "cron enqueue failed");
                                job_admin.push_scheduler_failure(spec.id.clone(), msg);
                            }
                        }
                        Ok(false) => {}
                        Err(e) => {
                            tracing::warn!(
                                schedule = %spec.id,
                                error = %e,
                                "cron fire claim failed"
                            );
                            job_admin.push_scheduler_failure(
                                spec.id.clone(),
                                format!("claim failed: {e}"),
                            );
                        }
                    }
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
