//! Long-lived worker assembly (Plan 4B).
//!
//! Builds a [`WorkerHost`] from Module job contributions and starts
//! [`JobWorker::run_forever`] without binding HTTP.

use crate::config::AppConfig;
use crate::runtime::RoleRuntime;
use forge_auth::DirectoryJobActorValidator;
use forge_jobs::{
    JobHandlerContribution, JobHandlerEntry, JobPrincipal, JobQueue, JobRegistry, JobWorker,
};
use forge_module_system::SharedUsers;
use std::sync::Arc;
use std::time::Duration;

/// Assembled job consumer ready to spawn (no side effects until [`run_worker_host`]).
pub struct WorkerHost {
    pub registry: Arc<JobRegistry>,
    pub queue: Arc<dyn JobQueue>,
    pub principal: JobPrincipal,
    pub idle: Duration,
}

/// Install contribution handlers once. Fails closed when database URL is missing.
pub fn build_worker_host(
    handlers: JobHandlerContribution,
    queue: Arc<dyn JobQueue>,
    config: &AppConfig,
) -> Result<WorkerHost, String> {
    if config
        .database_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_none()
    {
        return Err("FORGE_DATABASE_URL is required for worker/scheduler roles".into());
    }

    let mut registry = JobRegistry::new();
    for JobHandlerEntry {
        definition,
        handler,
    } in handlers.entries
    {
        registry.register(definition, handler);
    }

    Ok(WorkerHost {
        registry: Arc::new(registry),
        queue,
        principal: JobPrincipal {
            permissions: vec!["*".into()],
            ..Default::default()
        },
        idle: config.job_idle,
    })
}

/// Spawn `run_forever` into [`RoleRuntime`]. Never starts Axum.
pub fn run_worker_host(host: WorkerHost, users: SharedUsers, roles: &mut RoleRuntime) {
    let WorkerHost {
        registry,
        queue,
        principal,
        idle,
    } = host;
    let worker = JobWorker::new((*registry).clone(), queue)
        .with_actor_validator(DirectoryJobActorValidator::shared(users));
    let worker_cancel = worker.cancellation().clone();
    let handle = tokio::spawn(async move {
        worker.run_forever(&principal, idle).await;
    });
    roles.worker = Some((worker_cancel, handle));
    tracing::info!(
        idle_ms = idle.as_millis() as u64,
        "process role: worker started"
    );
}
