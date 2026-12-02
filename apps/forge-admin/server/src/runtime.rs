//! Role-aware process orchestration for API / Worker / Scheduler.

use forge_admin_system::SharedUsers;
use forge_admin_task::{PgScheduleStore, ScheduleStore};
use forge_auth::DirectoryJobActorValidator;
use forge_jobs::{JobEnvelope, JobPrincipal, JobQueue, JobRegistry, JobWorker};
use forge_kernel::core::Cancellation;
use forge_kernel::module::ModuleApp;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_web_axum::{serve_with_shutdown, ForgeAxumState};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Cancellation tokens for background roles started by this process.
#[derive(Default)]
pub struct RoleRuntime {
    pub worker_cancel: Option<Cancellation>,
    pub outbox_cancel: Option<Cancellation>,
    pub scheduler_cancel: Option<Cancellation>,
}

impl RoleRuntime {
    pub fn cancel_all(&self) {
        if let Some(c) = &self.worker_cancel {
            c.cancel();
        }
        if let Some(c) = &self.outbox_cancel {
            c.cancel();
        }
        if let Some(c) = &self.scheduler_cancel {
            c.cancel();
        }
    }
}

/// Start the transactional outbox relay when the role plan includes workers.
pub fn start_outbox_relay(
    plan: &RuntimeRolePlan,
    relay: forge_events::OutboxRelay<
        forge_events::PgOutboxStore,
        forge_events::EventDispatcher,
    >,
    batch: usize,
    roles: &mut RoleRuntime,
) {
    if !plan.workers {
        tracing::info!("process role: outbox relay disabled");
        return;
    }
    let cancel = Cancellation::new();
    roles.outbox_cancel = Some(cancel.clone());
    let idle = Duration::from_secs(1);
    tokio::spawn(async move {
        relay.run_forever(batch, idle, cancel).await;
    });
    tracing::info!(batch, "process role: outbox relay started");
}

/// Start the in-process job worker when the role plan includes workers.
pub fn start_worker(
    plan: &RuntimeRolePlan,
    registry: Arc<JobRegistry>,
    job_queue: Arc<dyn JobQueue>,
    users: SharedUsers,
    roles: &mut RoleRuntime,
) {
    if !plan.workers {
        tracing::info!("process role: workers disabled");
        return;
    }

    let worker = JobWorker::new((*registry).clone(), job_queue)
        .with_actor_validator(DirectoryJobActorValidator::shared(users));
    let worker_cancel = worker.cancellation().clone();
    roles.worker_cancel = Some(worker_cancel);
    tokio::spawn(async move {
        let system = JobPrincipal {
            permissions: vec!["*".into()],
            ..Default::default()
        };
        worker.run_forever(&system, Duration::from_secs(1)).await;
    });
    tracing::info!("process role: worker started");
}

/// Start the cron scheduler loop when the role plan includes the scheduler.
pub fn start_scheduler(
    plan: &RuntimeRolePlan,
    schedule_store: Arc<PgScheduleStore>,
    job_queue: Arc<dyn JobQueue>,
    roles: &mut RoleRuntime,
) {
    if !plan.scheduler {
        tracing::info!("process role: scheduler disabled");
        return;
    }

    let sched_cancel = Cancellation::new();
    let sched_cancel_loop = sched_cancel.clone();
    roles.scheduler_cancel = Some(sched_cancel);
    tokio::spawn(async move {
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
                    if let Ok(cron) = forge_jobs::CronSchedule::parse(&spec.cron) {
                        if cron.matches_unix(now) {
                            match schedule_store.try_claim_fire(&spec.id, minute).await {
                                Ok(true) => {
                                    let _ = job_queue
                                        .enqueue(JobEnvelope::new(
                                            spec.job.clone(),
                                            spec.payload.clone(),
                                        ))
                                        .await;
                                }
                                Ok(false) => {}
                                Err(e) => {
                                    tracing::warn!(
                                        schedule = %spec.id,
                                        error = %e,
                                        "cron fire claim failed"
                                    );
                                }
                            }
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
    tracing::info!("process role: scheduler started");
}

/// Serve HTTP when enabled; otherwise wait for shutdown without binding a port.
pub async fn serve_http_or_idle(
    plan: &RuntimeRolePlan,
    addr: SocketAddr,
    state: ForgeAxumState,
    mut module_app: ModuleApp,
    roles: RoleRuntime,
    shutdown_signal: impl std::future::Future<Output = ()> + Send + 'static,
) {
    let shutdown = async move {
        shutdown_signal.await;
        tracing::info!("shutdown signal received");
        roles.cancel_all();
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
        serve_with_shutdown(addr, state, shutdown)
            .await
            .expect("serve");
    } else {
        tracing::info!("process role: HTTP disabled (no bind on {addr})");
        // Keep DI/state alive for workers/scheduler until shutdown.
        let _state = state;
        shutdown.await;
    }
}
