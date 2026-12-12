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

pub async fn build(
    db: &PgDatabase,
    role_plan: &RuntimeRolePlan,
    handlers: JobHandlerContribution,
    users: SharedUsers,
    config: &AppConfig,
    job_queue: Arc<dyn JobQueue>,
    storage: Option<(SharedStorage, SharedAudit)>,
) -> Result<JobsBundle, String> {
    let mut has_demo_echo = false;
    let mut has_messaging_redispatch = false;
    let mut has_messaging_idempotency_gc = false;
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
        #[cfg(feature = "module-payment")]
        if definition.name == forge_module_payment::JOB_PAYMENT_RECOVER {
            has_payment_recovery = true;
        }
    }
    let schedule_store = Arc::new(PgScheduleStore::new(db.clone()));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Err(error) = schedule_store.ensure_next_fire(now).await {
        tracing::error!(error = %error, "schedule next_fire initialization failed");
    }
    let existing_schedules = schedule_store.list().await.unwrap_or_default();
    if role_plan.scheduler && has_demo_echo && existing_schedules.is_empty() {
        let _ = schedule_store
            .save(ScheduleSpec {
                id: "demo.echo.every-minute".into(),
                job: "demo.echo".into(),
                cron: "* * * * *".into(),
                payload: serde_json::json!({ "scheduled": true }),
                enabled: true,
                timezone: "UTC".into(),
                priority: 0,
                misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
                next_fire_at_unix: None,
                last_fire_at_unix: None,
                last_error: None,
            })
            .await;
    }
    #[cfg(feature = "module-payment")]
    if role_plan.scheduler
        && has_payment_recovery
        && !existing_schedules
            .iter()
            .any(|schedule| schedule.id == "payment.recover.every-minute")
    {
        let _ = schedule_store
            .save(ScheduleSpec {
                id: "payment.recover.every-minute".into(),
                job: forge_module_payment::JOB_PAYMENT_RECOVER.into(),
                cron: "* * * * *".into(),
                payload: serde_json::json!({
                    "older_than_secs": 300,
                    "limit": 100
                }),
                enabled: true,
                timezone: "UTC".into(),
                priority: 0,
                misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
                next_fire_at_unix: None,
                last_fire_at_unix: None,
                last_error: None,
            })
            .await;
    }
    if role_plan.scheduler
        && has_messaging_redispatch
        && !existing_schedules
            .iter()
            .any(|schedule| schedule.id == "messaging.redispatch.every-minute")
    {
        let _ = schedule_store
            .save(ScheduleSpec {
                id: "messaging.redispatch.every-minute".into(),
                job: forge_module_messaging::JOB_REDISPATCH.into(),
                cron: "* * * * *".into(),
                payload: serde_json::json!({}),
                enabled: true,
                timezone: "UTC".into(),
                priority: 0,
                misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
                next_fire_at_unix: None,
                last_fire_at_unix: None,
                last_error: None,
            })
            .await;
    }
    if role_plan.scheduler
        && has_messaging_idempotency_gc
        && !existing_schedules
            .iter()
            .any(|schedule| schedule.id == "messaging.idempotency_gc.daily")
    {
        let _ = schedule_store
            .save(ScheduleSpec {
                id: "messaging.idempotency_gc.daily".into(),
                job: forge_module_messaging::JOB_IDEMPOTENCY_GC.into(),
                cron: "0 4 * * *".into(),
                payload: serde_json::json!({}),
                enabled: true,
                timezone: "UTC".into(),
                priority: 0,
                misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
                next_fire_at_unix: None,
                last_fire_at_unix: None,
                last_error: None,
            })
            .await;
    }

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
    if role_plan.scheduler
        && !existing_schedules
            .iter()
            .any(|schedule| schedule.id == "task.job_runs.retention.daily")
    {
        let _ = schedule_store
            .save(ScheduleSpec {
                id: "task.job_runs.retention.daily".into(),
                job: RUN_RETENTION_JOB_NAME.into(),
                cron: "15 3 * * *".into(),
                payload: serde_json::json!({ "older_than_secs": 7 * 24 * 3600 }),
                enabled: true,
                timezone: "UTC".into(),
                priority: 0,
                misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
                next_fire_at_unix: None,
                last_fire_at_unix: None,
                last_error: None,
            })
            .await;
    }

    #[cfg(feature = "agent-run")]
    {
        use crate::ops::{PurgeAgentRunsJob, SharedRunStore, RUN_RETENTION_JOB_NAME as AGENT_RUN_RETENTION};
        use forge_run::{PgRunStore, RunLifecycleStore};
        let run_store = PgRunStore::shared(db);
        let shared = SharedRunStore::new(run_store as Arc<dyn RunLifecycleStore>);
        handlers.entries.push(JobHandlerEntry {
            definition: JobDefinition::new(AGENT_RUN_RETENTION)
                .permission("runs.create")
                .retryable(false),
            handler: Arc::new(PurgeAgentRunsJob::new(shared)),
        });
        if role_plan.scheduler {
            let _ = schedule_store
                .save(ScheduleSpec {
                    id: "agent.runs.retention.daily".into(),
                    job: AGENT_RUN_RETENTION.into(),
                    cron: "0 3 * * *".into(),
                    payload: serde_json::json!({}),
                    enabled: true,
                    timezone: "UTC".into(),
                    priority: 0,
                    misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
                    next_fire_at_unix: None,
                    last_fire_at_unix: None,
                    last_error: None,
                })
                .await;
        }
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
        if role_plan.scheduler
            && !existing_schedules
                .iter()
                .any(|schedule| schedule.id == "storage.reap.intents.every-5-minutes")
        {
            let _ = schedule_store
                .save(ScheduleSpec {
                    id: "storage.reap.intents.every-5-minutes".into(),
                    job: REAP_INTENTS_JOB.into(),
                    cron: "*/5 * * * *".into(),
                    payload: serde_json::json!({}),
                    enabled: true,
                    timezone: "UTC".into(),
                    priority: 0,
                    misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
                    next_fire_at_unix: None,
                    last_fire_at_unix: None,
                    last_error: None,
                })
                .await;
        }
        if role_plan.scheduler
            && !existing_schedules
                .iter()
                .any(|schedule| schedule.id == "storage.trash.purge.daily")
        {
            let _ = schedule_store
                .save(ScheduleSpec {
                    id: "storage.trash.purge.daily".into(),
                    job: PURGE_DELETED_JOB.into(),
                    cron: "0 4 * * *".into(),
                    payload: serde_json::json!({
                        "older_than_secs": 7 * 24 * 3600,
                        "limit": 100
                    }),
                    enabled: true,
                    timezone: "UTC".into(),
                    priority: 0,
                    misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
                    next_fire_at_unix: None,
                    last_fire_at_unix: None,
                    last_error: None,
                })
                .await;
        }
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
