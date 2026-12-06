//! Install Module-contributed job handlers; start workers/scheduler.

use crate::config::AppConfig;
use crate::runtime;
use crate::worker_host::{build_worker_host, run_worker_host};
use forge_data_postgres::PgDatabase;
use forge_jobs::{
    JobDefinition, JobHandlerContribution, JobHandlerEntry, JobQueue, ScheduleSpec,
};
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_system::SharedUsers;
use forge_module_task::{
    JobAdminState, PgScheduleStore, PurgeDeadLettersJob, ScheduleStore, SharedJobAdmin,
    RETENTION_JOB_NAME,
};
use std::sync::Arc;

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
) -> Result<JobsBundle, String> {
    let mut has_demo_echo = false;
    for JobHandlerEntry { definition, .. } in &handlers.entries {
        if definition.name == "demo.echo" {
            has_demo_echo = true;
        }
    }
    let schedule_store = Arc::new(PgScheduleStore::new(db.clone()));
    if role_plan.scheduler
        && has_demo_echo
        && schedule_store
            .list()
            .await
            .map(|v| v.is_empty())
            .unwrap_or(false)
    {
        let _ = schedule_store
            .save(ScheduleSpec {
                id: "demo.echo.every-minute".into(),
                job: "demo.echo".into(),
                cron: "* * * * *".into(),
                payload: serde_json::json!({ "scheduled": true }),
                enabled: true,
                timezone: "UTC".into(),
            })
            .await;
    }

    let mut handlers = handlers;
    handlers.entries.push(JobHandlerEntry {
        definition: JobDefinition::new(RETENTION_JOB_NAME)
            .permission("task.enqueue")
            .retryable(false),
        handler: Arc::new(PurgeDeadLettersJob::new(job_queue.clone())),
    });

    #[cfg(feature = "agent-run")]
    {
        use crate::ops::{PurgeAgentRunsJob, SharedRunStore, RUN_RETENTION_JOB_NAME};
        use forge_run::{PgRunStore, RunLifecycleStore};
        let run_store = PgRunStore::shared(db);
        let shared = SharedRunStore::new(run_store as Arc<dyn RunLifecycleStore>);
        handlers.entries.push(JobHandlerEntry {
            definition: JobDefinition::new(RUN_RETENTION_JOB_NAME)
                .permission("runs.create")
                .retryable(false),
            handler: Arc::new(PurgeAgentRunsJob::new(shared)),
        });
        if role_plan.scheduler {
            let _ = schedule_store
                .save(ScheduleSpec {
                    id: "agent.runs.retention.daily".into(),
                    job: RUN_RETENTION_JOB_NAME.into(),
                    cron: "0 3 * * *".into(),
                    payload: serde_json::json!({}),
                    enabled: true,
                    timezone: "UTC".into(),
                })
                .await;
        }
    }

    let host = build_worker_host(handlers, job_queue.clone(), config)?;
    let registry = Arc::clone(&host.registry);
    let job_admin = Arc::new(JobAdminState::new(
        job_queue.clone(),
        registry,
        schedule_store.clone(),
    ));
    let mut role_runtime = runtime::RoleRuntime::default();
    if role_plan.workers {
        run_worker_host(host, users, &mut role_runtime);
    } else {
        tracing::info!("process role: workers disabled");
    }
    runtime::start_scheduler(
        role_plan,
        schedule_store,
        job_queue,
        job_admin.clone(),
        &mut role_runtime,
    );

    Ok(JobsBundle {
        job_admin,
        role_runtime,
    })
}
