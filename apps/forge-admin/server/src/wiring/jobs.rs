//! Install Module-contributed job handlers; start workers/scheduler.

use crate::config::AppConfig;
use crate::runtime;
use crate::worker_host::{build_worker_host, run_worker_host};
use forge_admin_runtime::SharedAudit;
use forge_data_postgres::PgDatabase;
use forge_jobs::{
    JobDefinition, JobHandlerContribution, JobHandlerEntry, JobQueue, PgJobRunStore, ScheduleSpec,
};
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_storage::{
    PurgeDeletedFilesJob, ReapUploadIntentsJob, SharedStorage, PURGE_DELETED_JOB, REAP_INTENTS_JOB,
};
use forge_module_system::SharedUsers;
use forge_module_system::{PgCatalog, SharedCatalog};
use forge_module_task::{
    JobAdminState, PgScheduleStore, PurgeDeadLettersJob, PurgeJobRunsJob, ScheduleStore,
    SharedJobAdmin, RETENTION_JOB_NAME, RUN_RETENTION_JOB_NAME,
};
use std::sync::Arc;
use std::time::Duration;

pub struct JobsBundle {
    pub job_admin: SharedJobAdmin,
    pub role_runtime: runtime::RoleRuntime,
}

async fn ensure_schedule(
    store: &PgScheduleStore,
    existing: &[ScheduleSpec],
    enabled: bool,
    id: &str,
    job: &str,
    cron: &str,
    payload: serde_json::Value,
) {
    if !enabled || existing.iter().any(|schedule| schedule.id == id) {
        return;
    }
    let _ = store
        .save(ScheduleSpec {
            id: id.into(),
            job: job.into(),
            cron: cron.into(),
            payload,
            enabled: true,
            timezone: "UTC".into(),
            priority: 0,
            misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
            next_fire_at_unix: None,
            last_fire_at_unix: None,
            last_error: None,
            enqueued_by: None,
        })
        .await;
}

pub async fn build(
    db: &PgDatabase,
    role_plan: &RuntimeRolePlan,
    handlers: JobHandlerContribution,
    users: SharedUsers,
    config: &AppConfig,
    job_queue: Arc<dyn JobQueue>,
    storage: Option<(SharedStorage, SharedAudit)>,
    system: Option<(Arc<PgCatalog>, SharedCatalog)>,
) -> Result<JobsBundle, String> {
    let mut has_demo_echo = false;
    let mut has_messaging_redispatch = false;
    let mut has_messaging_idempotency_gc = false;
    #[cfg(feature = "module-ai")]
    let mut has_ai_usage_rollup = false;
    #[cfg(feature = "module-payment")]
    let mut has_payment_recovery = false;
    for JobHandlerEntry { definition, .. } in &handlers.entries {
        if definition.name == "demo.echo" {
            has_demo_echo = true;
        }
        if definition.name == forge_module_messaging::JOB_REDISPATCH {
            has_messaging_redispatch = true;
        }
        if definition.name == forge_module_messaging::JOB_IDEMPOTENCY_GC {
            has_messaging_idempotency_gc = true;
        }
        #[cfg(feature = "module-ai")]
        if definition.name == forge_module_ai::USAGE_ROLLUP_JOB {
            has_ai_usage_rollup = true;
        }
        #[cfg(feature = "module-payment")]
        if definition.name == forge_module_payment::JOB_PAYMENT_RECOVER {
            has_payment_recovery = true;
        }
    }
    let schedule_store = Arc::new(PgScheduleStore::new(db.clone()));
    schedule_store
        .ensure_schema()
        .await
        .map_err(|error| format!("schedule schema: {error}"))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Err(error) = schedule_store.ensure_next_fire(now).await {
        tracing::error!(error = %error, "schedule next_fire initialization failed");
    }
    let existing_schedules = schedule_store.list().await.unwrap_or_default();
    ensure_schedule(
        &schedule_store,
        &existing_schedules,
        role_plan.scheduler && has_demo_echo && existing_schedules.is_empty(),
        "demo.echo.every-minute",
        "demo.echo",
        "* * * * *",
        serde_json::json!({ "scheduled": true }),
    )
    .await;
    #[cfg(feature = "module-payment")]
    ensure_schedule(
        &schedule_store,
        &existing_schedules,
        role_plan.scheduler && has_payment_recovery,
        "payment.recover.every-minute",
        forge_module_payment::JOB_PAYMENT_RECOVER,
        "* * * * *",
        serde_json::json!({ "older_than_secs": 300, "limit": 100 }),
    )
    .await;
    ensure_schedule(
        &schedule_store,
        &existing_schedules,
        role_plan.scheduler && has_messaging_redispatch,
        "messaging.redispatch.every-minute",
        forge_module_messaging::JOB_REDISPATCH,
        "* * * * *",
        serde_json::json!({}),
    )
    .await;
    ensure_schedule(
        &schedule_store,
        &existing_schedules,
        role_plan.scheduler && has_messaging_idempotency_gc,
        "messaging.idempotency_gc.daily",
        forge_module_messaging::JOB_IDEMPOTENCY_GC,
        "0 4 * * *",
        serde_json::json!({}),
    )
    .await;
    #[cfg(feature = "module-ai")]
    ensure_schedule(
        &schedule_store,
        &existing_schedules,
        role_plan.scheduler && has_ai_usage_rollup,
        "ai.usage_rollup.daily",
        forge_module_ai::USAGE_ROLLUP_JOB,
        "15 1 * * *",
        serde_json::json!({}),
    )
    .await;

    let job_runs = Arc::new(PgJobRunStore::new(db.clone()));
    if let Err(error) = job_runs.ensure_schema().await {
        tracing::warn!(error = %error, "job run schema ensure failed; migration 27 may be pending");
    }

    let mut handlers = handlers;
    handlers.entries.push(JobHandlerEntry {
        definition: JobDefinition::new(RETENTION_JOB_NAME)
            .permission("task.enqueue")
            .retryable(false),
        handler: Arc::new(PurgeDeadLettersJob::new(job_queue.clone())),
    });
    handlers.entries.push(JobHandlerEntry {
        definition: JobDefinition::new(RUN_RETENTION_JOB_NAME)
            .permission("task.enqueue")
            .retryable(false),
        handler: Arc::new(PurgeJobRunsJob::new(job_runs.clone())),
    });
    ensure_schedule(
        &schedule_store,
        &existing_schedules,
        role_plan.scheduler,
        "task.job_runs.retention.daily",
        RUN_RETENTION_JOB_NAME,
        "15 3 * * *",
        serde_json::json!({ "older_than_secs": 7 * 24 * 3600 }),
    )
    .await;

    if let Some((pg_catalog, system_catalog)) = system {
        use crate::ops::{
            PgTenantProjection, PgTenantPurge, TenantProjectionJob, TenantPurgeJob, READ_MODEL_JOB,
            TENANT_PURGE_JOB,
        };
        let projection = Arc::new(PgTenantProjection::new(
            pg_catalog,
            system_catalog.clone(),
        ));
        handlers.entries.push(JobHandlerEntry {
            definition: JobDefinition::new(READ_MODEL_JOB)
                .permission("system.tenant.access")
                .retryable(true),
            handler: Arc::new(TenantProjectionJob::new(projection)),
        });
        let retention_days = std::env::var("FORGE_TENANT_RETENTION_DAYS")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(30);
        let apply = matches!(
            std::env::var("FORGE_TENANT_PURGE_APPLY")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "1" | "true" | "yes"
        );
        handlers.entries.push(JobHandlerEntry {
            definition: JobDefinition::new(TENANT_PURGE_JOB)
                .permission("system.tenant.delete")
                .retryable(false),
            handler: Arc::new(TenantPurgeJob::new(
                Arc::new(PgTenantPurge::new(system_catalog)),
                retention_days,
                apply,
            )),
        });
        ensure_schedule(
            &schedule_store,
            &existing_schedules,
            role_plan.scheduler,
            "system.read_model.project.10min",
            READ_MODEL_JOB,
            "*/10 * * * *",
            serde_json::json!({}),
        )
        .await;
        // Dry-run unless FORGE_TENANT_PURGE_APPLY opts into deletion.
        ensure_schedule(
            &schedule_store,
            &existing_schedules,
            role_plan.scheduler,
            "system.tenant.purge.daily",
            TENANT_PURGE_JOB,
            "0 5 * * *",
            serde_json::json!({}),
        )
        .await;
    }

    #[cfg(feature = "agent-run")]
    {
        use crate::ops::{
            PurgeAgentRunsJob, SharedRunStore, RUN_RETENTION_JOB_NAME as AGENT_RUN_RETENTION,
        };
        use forge_run::{PgRunStore, RunLifecycleStore};
        let run_store = PgRunStore::shared(db);
        let shared = SharedRunStore::new(run_store as Arc<dyn RunLifecycleStore>);
        handlers.entries.push(JobHandlerEntry {
            definition: JobDefinition::new(AGENT_RUN_RETENTION)
                .permission("runs.create")
                .retryable(false),
            handler: Arc::new(PurgeAgentRunsJob::new(shared)),
        });
        ensure_schedule(
            &schedule_store,
            &existing_schedules,
            role_plan.scheduler,
            "agent.runs.retention.daily",
            AGENT_RUN_RETENTION,
            "0 3 * * *",
            serde_json::json!({}),
        )
        .await;
    }

    if let Some((storage, audit)) = storage {
        handlers.entries.push(JobHandlerEntry {
            definition: JobDefinition::new(REAP_INTENTS_JOB)
                .permission("storage.delete")
                .retryable(true)
                .timeout(Duration::from_secs(600)),
            handler: Arc::new(ReapUploadIntentsJob::new(storage.clone(), audit.clone())),
        });
        handlers.entries.push(JobHandlerEntry {
            definition: JobDefinition::new(PURGE_DELETED_JOB)
                .permission("storage.delete")
                .retryable(true)
                .timeout(Duration::from_secs(600)),
            handler: Arc::new(PurgeDeletedFilesJob::new(storage, audit)),
        });
        ensure_schedule(
            &schedule_store,
            &existing_schedules,
            role_plan.scheduler,
            "storage.reap.intents.every-5-minutes",
            REAP_INTENTS_JOB,
            "*/5 * * * *",
            serde_json::json!({}),
        )
        .await;
        ensure_schedule(
            &schedule_store,
            &existing_schedules,
            role_plan.scheduler,
            "storage.trash.purge.daily",
            PURGE_DELETED_JOB,
            "0 4 * * *",
            serde_json::json!({ "older_than_secs": 7 * 24 * 3600, "limit": 100 }),
        )
        .await;
    }

    let host = build_worker_host(handlers, job_queue.clone(), job_runs.clone(), config)?;
    let registry = Arc::clone(&host.registry);
    let job_admin = Arc::new(JobAdminState::new(
        job_queue.clone(),
        registry,
        schedule_store.clone(),
        job_runs.clone(),
    ));
    let mut role_runtime = runtime::RoleRuntime::default();
    if role_plan.workers {
        run_worker_host(host, users, &mut role_runtime);
    } else {
        tracing::info!("process role: workers disabled");
    }
    runtime::start_scheduler(role_plan, job_queue, job_admin.clone(), &mut role_runtime);

    Ok(JobsBundle {
        job_admin,
        role_runtime,
    })
}
