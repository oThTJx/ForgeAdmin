//! Install Module-contributed job handlers; start workers/scheduler.

use crate::runtime;
use forge_data_postgres::PgDatabase;
use forge_jobs::{
    JobHandlerContribution, JobHandlerEntry, JobQueue, JobRegistry, PgJobQueue, ScheduleSpec,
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
) -> Result<JobsBundle, String> {
    let pg_queue = Arc::new(PgJobQueue::new(db.clone()));
    let job_queue: Arc<dyn JobQueue> = pg_queue;
    let mut registry = JobRegistry::new();
    let mut has_demo_echo = false;
    for JobHandlerEntry {
        definition,
        handler,
    } in handlers.entries
    {
        if definition.name == "demo.echo" {
            has_demo_echo = true;
        }
        registry.register(definition, handler);
    }
    let registry = Arc::new(registry);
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

    let mut role_runtime = runtime::RoleRuntime::default();
    runtime::start_worker(
        role_plan,
        registry.clone(),
        job_queue.clone(),
        users,
        &mut role_runtime,
    );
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
