//! Install Module-contributed job handlers; start workers/scheduler.

use crate::config::AppConfig;
use crate::runtime;
use crate::worker_host::{build_worker_host, run_worker_host};
use forge_data_postgres::PgDatabase;
use forge_jobs::{
    JobHandlerContribution, JobHandlerEntry, JobQueue, PgJobQueue, ScheduleSpec,
};
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_system::SharedUsers;
use forge_module_task::{JobAdminState, PgScheduleStore, ScheduleStore, SharedJobAdmin};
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
) -> Result<JobsBundle, String> {
    let pg_queue = Arc::new(PgJobQueue::new(db.clone()));
    let job_queue: Arc<dyn JobQueue> = pg_queue;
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
            })
            .await;
    }

    let host = build_worker_host(handlers, job_queue.clone(), config)?;
    let registry = Arc::clone(&host.registry);
    let mut role_runtime = runtime::RoleRuntime::default();
    if role_plan.workers {
        run_worker_host(host, users, &mut role_runtime);
    } else {
        tracing::info!("process role: workers disabled");
    }
    runtime::start_scheduler(
        role_plan,
        schedule_store.clone(),
        job_queue.clone(),
        &mut role_runtime,
    );

    Ok(JobsBundle {
        job_admin: Arc::new(JobAdminState::new(job_queue, registry, schedule_store)),
        role_runtime,
    })
}
