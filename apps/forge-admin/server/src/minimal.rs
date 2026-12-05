//! Non-Admin (`HostKind::Minimal`) host paths: api health and worker roles.

use crate::config::AppConfig;
use crate::obs::{install_observability, shutdown_signal};
use crate::runtime;
use crate::wiring::modules::{self, ModuleAssembly};
use crate::worker_host::{build_worker_host, run_worker_host};
use forge_compose::{HostKind, ResolvedProfile};
use forge_data::{Executor, SharedExecutor};
use forge_data_postgres::PgDatabase;
use forge_jobs::{JobQueue, PgJobQueue};
use forge_kernel::module::{ModuleBuildContext, ServiceBag};
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_system::SharedUsers;
use forge_web::Router;
use forge_web_axum::ForgeAxumState;
use std::sync::Arc;

/// Run a minimal profile: HTTP from module routers and/or in-process job worker.
pub async fn run(config: AppConfig, resolved: ResolvedProfile) -> Result<(), String> {
    if resolved.kind != HostKind::Minimal {
        return Err(format!(
            "minimal host requires HostKind::Minimal, got {:?}",
            resolved.kind
        ));
    }

    let role_plan = RuntimeRolePlan::for_role(config.process_role);
    install_observability(&config);
    tracing::info!(
        profile = %resolved.name,
        role = %config.process_role,
        ?role_plan,
        "minimal host"
    );

    let needs_db = role_plan.workers || role_plan.scheduler;
    let db = if needs_db {
        let url = config
            .database_url
            .as_deref()
            .filter(|s| !s.trim().is_empty());
        let url = url.ok_or_else(|| {
            "FORGE_DATABASE_URL is required for worker/scheduler roles".to_string()
        })?;
        Some(
            PgDatabase::connect(url)
                .await
                .map_err(|e| format!("connect Postgres failed: {e}"))?,
        )
    } else if let Some(url) = config
        .database_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(
            PgDatabase::connect(url)
                .await
                .map_err(|e| format!("connect Postgres failed: {e}"))?,
        )
    } else {
        None
    };

    let mut bag = ServiceBag::new();
    if let Some(ref db) = db {
        let executor: Arc<dyn Executor> = Arc::new(db.clone());
        bag.insert(Arc::new(SharedExecutor(executor)));
    }
    let build_ctx = ModuleBuildContext::new(Arc::new(bag));
    let mut modules = modules::assemble_minimal(&resolved, &build_ctx)?;

    modules
        .registration
        .start()
        .await
        .map_err(|e| format!("start modules: {e}"))?;

    let module_ids: Vec<String> = resolved
        .modules
        .iter()
        .filter(|r| r.enable)
        .map(|r| r.module.clone())
        .collect();
    tracing::info!(?module_ids, "minimal modules");

    let mut roles = runtime::RoleRuntime::default();
    if role_plan.workers {
        let worker_db = db
            .as_ref()
            .ok_or_else(|| "minimal worker requires FORGE_DATABASE_URL".to_string())?;
        start_minimal_worker(&config, &mut modules, &mut roles, worker_db).await?;
    }
    if role_plan.scheduler {
        return Err("minimal host does not support --role scheduler yet".into());
    }

    // Health (and other minimal modules) register on RouterContribution; serve both.
    let router = merge_minimal_router(
        modules.public_routes.clone(),
        modules.protected_routes.clone(),
    );

    let module_app = modules
        .registration
        .finish()
        .map_err(|e| format!("seal module DI: {e}"))?;

    let container = module_app.container().clone();
    let state = ForgeAxumState::new(container, router).max_body_bytes(config.max_body_bytes());
    let addr = config.listen.socket_addr().expect("listen addr");

    if role_plan.http {
        println!(
            "Forge minimal profile={} on http://{addr} (role={})",
            resolved.name, config.process_role
        );
    } else {
        println!(
            "Forge minimal profile={} role={} (HTTP disabled; modules={:?})",
            resolved.name, config.process_role, module_ids
        );
    }

    runtime::serve_http_or_idle(
        &role_plan,
        addr,
        state,
        module_app,
        roles,
        shutdown_signal(),
    )
    .await;
    Ok(())
}

fn merge_minimal_router(public: Router, protected: Router) -> Router {
    public.merge(protected)
}

async fn start_minimal_worker(
    config: &AppConfig,
    modules: &mut ModuleAssembly,
    roles: &mut runtime::RoleRuntime,
    db: &PgDatabase,
) -> Result<(), String> {
    let handlers = std::mem::take(&mut modules.job_handlers);
    let queue: Arc<dyn JobQueue> = match worker_queue_backend() {
        WorkerQueueBackend::Postgres => {
            let queue = PgJobQueue::new(db.clone());
            queue
                .ensure_schema()
                .await
                .map_err(|e| format!("worker job schema: {e}"))?;
            Arc::new(queue)
        }
    };
    let host = build_worker_host(handlers, queue, config)?;
    // Minimal worker profile has no Admin user directory; use an empty shared stub.
    let users: SharedUsers = Arc::new(forge_auth::MemoryUserDirectory::new());
    run_worker_host(host, users, roles);
    tracing::info!(backend = ?worker_queue_backend(), "minimal host: job worker started");
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkerQueueBackend {
    Postgres,
}

fn worker_queue_backend() -> WorkerQueueBackend {
    WorkerQueueBackend::Postgres
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_worker_uses_postgres_queue() {
        assert_eq!(worker_queue_backend(), WorkerQueueBackend::Postgres);
    }
}
