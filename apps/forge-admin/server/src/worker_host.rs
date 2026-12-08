//! Long-lived worker assembly (Plan 4B).
//!
//! Builds a [`WorkerHost`] from Module job contributions and starts
//! [`JobWorker::run_forever`] without binding HTTP.

use crate::config::AppConfig;
use crate::runtime::RoleRuntime;
use forge_auth::DirectoryJobActorValidator;
use forge_jobs::{
    JobHandlerContribution, JobHandlerEntry, JobOutcome, JobPrincipal, JobQueue, JobRegistry,
    JobWorker,
};
use forge_module_system::SharedUsers;
use forge_web_axum::{record_domain_failure, DOMAIN_JOB};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Assembled job consumer ready to spawn (no side effects until [`run_worker_host`]).
pub struct WorkerHost {
    pub registry: Arc<JobRegistry>,
    pub queue: Arc<dyn JobQueue>,
    pub principal: JobPrincipal,
    pub idle: Duration,
    pub probe_path: PathBuf,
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
        registry
            .register(definition, handler)
            .map_err(|e| format!("job registry: {e}"))?; // DuplicateJob fails closed
    }

    Ok(WorkerHost {
        registry: Arc::new(registry),
        queue,
        principal: JobPrincipal {
            permissions: vec!["*".into()],
            ..Default::default()
        },
        idle: config.job_idle,
        probe_path: config.worker_probe_path.clone(),
    })
}

/// Spawn `run_forever` into [`RoleRuntime`]. Never starts Axum.
pub fn run_worker_host(host: WorkerHost, users: SharedUsers, roles: &mut RoleRuntime) {
    let WorkerHost {
        registry,
        queue,
        principal,
        idle,
        probe_path,
    } = host;
    let worker = JobWorker::new((*registry).clone(), queue)
        .with_actor_validator(DirectoryJobActorValidator::shared(users));
    let worker_cancel = worker.cancellation().clone();
    let probe_cancel = worker_cancel.clone();
    let probe_idle = idle;
    let probe_path_for_loop = probe_path.clone();
    let probe_handle = tokio::spawn(async move {
        refresh_worker_probe_loop(&probe_path_for_loop, probe_idle, probe_cancel).await;
    });
    let handle = tokio::spawn(async move {
        loop {
            if worker.cancellation().is_cancelled() {
                break;
            }
            match worker.run_once(&principal).await {
                Some(outcome) => {
                    if matches!(outcome, JobOutcome::Failed { .. }) {
                        record_domain_failure(DOMAIN_JOB);
                    }
                    if matches!(outcome, JobOutcome::Cancelled)
                        || worker.cancellation().is_cancelled()
                    {
                        break;
                    }
                }
                None => tokio::time::sleep(idle).await,
            }
        }
    });
    roles.worker = Some((worker_cancel, handle));
    // Keep the probe task alive for the process lifetime; abort with the worker cancel path.
    tokio::spawn(async move {
        let _ = probe_handle.await;
    });
    tracing::info!(
        idle_ms = idle.as_millis() as u64,
        probe = %probe_path.display(),
        "process role: worker started"
    );
}

async fn refresh_worker_probe_loop(
    path: &Path,
    idle: Duration,
    cancel: forge_kernel::core::Cancellation,
) {
    let interval = (idle / 2).max(Duration::from_millis(500));
    loop {
        if cancel.is_cancelled() {
            break;
        }
        if let Err(e) = write_worker_probe(path) {
            tracing::warn!(error = %e, path = %path.display(), "worker probe write failed");
        }
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tokio::time::sleep(interval) => {}
        }
    }
}

fn write_worker_probe(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let body = format!(r#"{{"ok":true,"ts":{ts}}}"#);
    std::fs::write(path, body)
}
