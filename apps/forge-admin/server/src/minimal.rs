//! Non-Admin (`HostKind::Minimal`) host paths: api health and worker roles.

use crate::config::AppConfig;
use crate::host_services::HostServices;
use crate::obs::{install_observability, shutdown_signal};
use crate::runtime;
use crate::wiring::modules::{self, MessagingAssembleSlots, ModuleAssembly};
use crate::worker_host::{build_worker_host, run_worker_host};
use axum::Router;
use forge_compose::{HostKind, ResolvedProfile};
use forge_data::{Executor, SharedExecutor};
use forge_data_postgres::PgDatabase;
use forge_jobs::{JobQueue, JobRunStore, PgJobQueue, PgJobRunStore};
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_messaging::{
    AudienceResolverSlot, CampaignStoreSlot, EmailTransportSlot, InboxStoreSlot, JobQueueSlot,
    RealtimeHubSlot, RecipientDirectorySlot, SmsTransportSlot, SuppressionStoreSlot,
};
use forge_module_system::SharedUsers;
use forge_web_axum::prepare_router;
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

    let has_messaging = resolved
        .modules
        .iter()
        .any(|module| module.enable && module.module == forge_module_messaging::MODULE_ID);
    let job_queue: Option<Arc<dyn JobQueue>> = if needs_db || has_messaging {
        let database = db.as_ref().ok_or_else(|| {
            if needs_db {
                "FORGE_DATABASE_URL is required for worker/scheduler roles".to_string()
            } else {
                "messaging requires FORGE_DATABASE_URL for its job queue".to_string()
            }
        })?;
        let queue = PgJobQueue::new(database.clone());
        queue
            .ensure_schema()
            .await
            .map_err(|e| format!("worker job schema: {e}"))?;
        Some(Arc::new(queue))
    } else {
        None
    };
    let messaging = if has_messaging {
        Some(minimal_messaging_slots(job_queue.clone().ok_or_else(
            || "messaging requires FORGE_DATABASE_URL for its job queue".to_string(),
        )?))
    } else {
        None
    };
    let host = HostServices {
        executor: db.as_ref().map(|db| {
            let executor: Arc<dyn Executor> = Arc::new(db.clone());
            SharedExecutor(executor)
        }),
        messaging,
        ..HostServices::default()
    };
    let mut modules = modules::assemble_minimal(&resolved, &host)?;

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
        let queue = job_queue
            .clone()
            .ok_or_else(|| "minimal worker requires FORGE_DATABASE_URL".to_string())?;
        let database = db
            .as_ref()
            .ok_or_else(|| "minimal worker requires FORGE_DATABASE_URL".to_string())?;
        let runs: Arc<dyn JobRunStore> = Arc::new(PgJobRunStore::new(database.clone()));
        start_minimal_worker(&config, &mut modules, &mut roles, queue, runs)?;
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
        .map_err(|e| format!("seal module app: {e}"))?;

    let router = prepare_router(router, config.max_body_bytes());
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
        router,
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

fn start_minimal_worker(
    config: &AppConfig,
    modules: &mut ModuleAssembly,
    roles: &mut runtime::RoleRuntime,
    queue: Arc<dyn JobQueue>,
    runs: Arc<dyn JobRunStore>,
) -> Result<(), String> {
    let handlers = std::mem::take(&mut modules.job_handlers);
    let host = build_worker_host(handlers, queue, runs, config)?;
    // Minimal worker profile has no Admin user directory; use an empty shared stub.
    let users: SharedUsers = Arc::new(forge_auth::MemoryUserDirectory::new());
    run_worker_host(host, users, roles);
    tracing::info!(backend = "postgres", "minimal host: job worker started");
    Ok(())
}

fn minimal_messaging_slots(queue: Arc<dyn JobQueue>) -> MessagingAssembleSlots {
    let templates = Arc::new(forge_module_messaging::TemplateService::seeded_memory());
    MessagingAssembleSlots {
        audience: AudienceResolverSlot(Arc::new(forge_module_messaging::StaticAudienceResolver {
            all_user_ids: Vec::new(),
        })),
        inbox: InboxStoreSlot(Arc::new(forge_module_messaging::MemoryInboxStore::new())),
        campaigns: CampaignStoreSlot(Arc::new(forge_module_messaging::MemoryCampaignStore::new())),
        recipients: RecipientDirectorySlot(Arc::new(
            forge_module_messaging::KindDispatchDirectory::new(
                Arc::new(forge_module_messaging::EmptyRecipientDirectory),
                Arc::new(forge_module_messaging::EmptyRecipientDirectory),
            ),
        )),
        suppressions: SuppressionStoreSlot(Arc::new(
            forge_module_messaging::MemorySuppressionStore::new(),
        )),
        hub: RealtimeHubSlot(Arc::new(forge_module_messaging::RealtimeHub::new())),
        email: EmailTransportSlot(Arc::new(forge_module_messaging::LogEmailTransport)),
        sms: SmsTransportSlot(Arc::new(
            forge_module_messaging::DisabledSmsTransport::default(),
        )),
        job_queue: JobQueueSlot(Some(queue)),
        idempotency: forge_module_messaging::IdempotencyStoreSlot(Arc::new(
            forge_module_messaging::MemoryIdempotencyStore::new(),
        )),
        snapshot: forge_module_messaging::RecipientSnapshotStoreSlot(Arc::new(
            forge_module_messaging::MemoryRecipientSnapshotStore::new(),
        )),
        template_store: forge_module_messaging::TemplateStoreSlot(templates.store().clone()),
        templates: forge_module_messaging::TemplateCatalogSlot(templates),
        policy: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_jobs::MemoryJobQueue;

    #[test]
    fn minimal_messaging_slots_bind_the_shared_queue() {
        let queue: Arc<dyn JobQueue> = Arc::new(MemoryJobQueue::new());
        let slots = minimal_messaging_slots(queue.clone());
        assert!(slots.job_queue.0.is_some());
        assert!(Arc::ptr_eq(&slots.job_queue.0.expect("queue"), &queue));
    }
}
