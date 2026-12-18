//! Optional task/jobs Module: queue, registered jobs, cron schedules, dead letters.

mod echo;
mod retention;
mod routes;
mod schedules;

pub use echo::EchoJob;
pub use retention::{
    PurgeDeadLettersJob, PurgeJobRunsJob, RETENTION_JOB_NAME, RUN_RETENTION_JOB_NAME,
};
pub use routes::{protected_routes as task_protected_routes, TaskHttpState};

#[cfg(feature = "postgres")]
mod pg_schedules;

pub use schedules::{
    DueSchedule, MemoryScheduleStore, ScheduleFuture, ScheduleResult, ScheduleStore,
};

#[cfg(feature = "postgres")]
pub use pg_schedules::{PgScheduleStore, SCHEMA_SQL as PG_SCHEDULES_SCHEMA_SQL};

use forge_admin_runtime::{button_seed, i18n_map, AdminResourceSpec, MenuSeed};
use forge_admin_runtime::MenuSurface;
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_jobs::{JobEnvelope, JobQueue, JobRegistry, JobRunStore};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub const MODULE_ID: &str = "forge.module.task";

/// Visible scheduler enqueue / claim failure (newest first, capped).
#[derive(Debug, Clone, serde::Serialize)]
pub struct SchedulerFailure {
    pub at_unix: u64,
    pub schedule_id: String,
    pub message: String,
}

#[derive(Clone)]
pub struct JobAdminState {
    pub(crate) queue: Arc<dyn JobQueue>,
    pub(crate) registry: Arc<JobRegistry>,
    pub(crate) schedules: Arc<dyn ScheduleStore>,
    pub(crate) runs: Arc<dyn JobRunStore>,
    pub(crate) recent: Arc<Mutex<Vec<JobEnvelope>>>,
    pub(crate) scheduler_failures: Arc<Mutex<Vec<SchedulerFailure>>>,
}

impl JobAdminState {
    pub fn new(
        queue: Arc<dyn JobQueue>,
        registry: Arc<JobRegistry>,
        schedules: Arc<dyn ScheduleStore>,
        runs: Arc<dyn JobRunStore>,
    ) -> Self {
        Self {
            queue,
            registry,
            schedules,
            runs,
            recent: Arc::new(Mutex::new(Vec::new())),
            scheduler_failures: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn queue(&self) -> Arc<dyn JobQueue> {
        self.queue.clone()
    }

    pub fn schedules(&self) -> Arc<dyn ScheduleStore> {
        self.schedules.clone()
    }

    pub fn runs(&self) -> Arc<dyn JobRunStore> {
        self.runs.clone()
    }

    pub fn scheduler_failures(&self) -> Arc<Mutex<Vec<SchedulerFailure>>> {
        self.scheduler_failures.clone()
    }

    pub fn push_scheduler_failure(
        &self,
        schedule_id: impl Into<String>,
        message: impl Into<String>,
    ) {
        let mut g = self.scheduler_failures.lock().expect("poison");
        g.insert(
            0,
            SchedulerFailure {
                at_unix: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
                schedule_id: schedule_id.into(),
                message: message.into(),
            },
        );
        g.truncate(50);
    }
}

pub type SharedJobAdmin = Arc<JobAdminState>;

pub struct TaskModule;

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    // No hard require on admin.system so Profile `worker` can mount task alone.
    ModuleDescriptor::new(MODULE_ID).module_kind(forge_kernel::module::ModuleKind::Platform)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("admin.task")
        .provides("jobs.queue")
}

pub fn build() -> ModuleResult<std::sync::Arc<dyn ContributedModule>> {
    Ok(std::sync::Arc::new(TaskModule))
}

fn permission_codes() -> Vec<&'static str> {
    vec!["task.access", "task.enqueue", "task.run", "task.schedule"]
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes().into_iter().map(str::to_string).collect()
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    let mut menus = vec![MenuSeed {
        id: "ops.jobs".into(),
        parent_id: Some("ops".into()),
        title: "任务队列".into(),
        title_i18n: i18n_map("任务队列", "Jobs"),
        path: Some("/ops/jobs".into()),
        component_key: Some("ops.jobs".into()),
        permission: Some("task.access".into()),
        menu_type: "menu".into(),
            surface: Some(MenuSurface::Base),
        sort: 1,
        owner_id: owner.into(),
        icon: Some("ri:timer-flash-line".into()),
        ..MenuSeed::default()
    }];
    menus.push(button_seed(
        "ops.jobs",
        "task.enqueue",
        "入队任务",
        "Enqueue job",
        1,
        owner,
            MenuSurface::Base,
        ));
    menus.push(button_seed(
        "ops.jobs",
        "task.run",
        "立即执行",
        "Run now",
        2,
        owner,
            MenuSurface::Base,
        ));
    menus.push(button_seed(
        "ops.jobs",
        "task.schedule",
        "管理调度",
        "Manage schedules",
        3,
        owner,
            MenuSurface::Base,
        ));
    menus
}

fn audit_resources() -> Vec<AdminResourceSpec> {
    use forge_admin_runtime::{AdminActionSpec, AdminFieldSpec};
    use forge_contracts::admin::{RelationSpec, ResourceViews, ViewKind, ViewSpec};

    let views = |list: &[&str], form: &[&str]| ResourceViews {
        list: ViewSpec {
            kind: ViewKind::List,
            enabled: true,
            component_key: None,
            fields: list.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
        create: ViewSpec {
            kind: ViewKind::Create,
            enabled: true,
            component_key: None,
            fields: form.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
        edit: ViewSpec {
            kind: ViewKind::Edit,
            enabled: true,
            component_key: None,
            fields: form.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
        detail: ViewSpec {
            kind: ViewKind::Detail,
            enabled: true,
            component_key: None,
            fields: list.iter().map(|s| (*s).to_string()).collect(),
            labels: None,
        },
    };

    let mut jobs = AdminResourceSpec::new("task.jobs", "task.access")
        .owner(MODULE_ID)
        .action(AdminActionSpec::record("create").permission("task.enqueue"))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("name").required())
        .field(AdminFieldSpec::int("attempt").read_only())
        .field(AdminFieldSpec::text("enqueued_by").read_only())
        .relation(RelationSpec::has_many(
            "schedules",
            "name",
            "task.schedules",
            "job",
        ));
    jobs.views = views(&["id", "name", "attempt", "enqueued_by"], &["name"]);

    let mut schedules = AdminResourceSpec::new("task.schedules", "task.access")
        .owner(MODULE_ID)
        .action(AdminActionSpec::record("create").permission("task.schedule"))
        .action(AdminActionSpec::record("update").permission("task.schedule"))
        .action(AdminActionSpec::record("delete").permission("task.schedule"))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("job").required())
        .field(AdminFieldSpec::text("cron").required())
        .field(AdminFieldSpec::text("timezone"))
        .field(AdminFieldSpec::json("payload"))
        .field(AdminFieldSpec::bool("enabled"))
        .relation(RelationSpec::belongs_to("job", "task.jobs", "name"));
    schedules.views = views(
        &["id", "job", "cron", "enabled"],
        &["job", "cron", "payload", "enabled"],
    );

    vec![jobs, schedules]
}

impl Module for TaskModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for TaskModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        use crate::EchoJob;
        use forge_admin_runtime::{
            AdminResourceContribution, MenuContribution, MigrationContribution,
            PermissionContribution,
        };
        use forge_jobs::{JobDefinition, JobHandlerContribution};
        use std::sync::Arc;

        Ok(ModuleContributions {
            migrations: MigrationContribution::owner(MODULE_ID),
            jobs: JobHandlerContribution::single(
                JobDefinition::new("demo.echo").permission("task.run"),
                Arc::new(EchoJob),
            ),
            menus: MenuContribution::from_seeds(contributed_menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            resources: AdminResourceContribution::from_resources(audit_resources()),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec![
                        "/admin/job-schedules".into(),
                        "/admin/jobs".into(),
                        "/admin/task.jobs".into(),
                        "/admin/task.schedules".into(),
                    ],
                }],
            },
            ..ModuleContributions::default()
        })
    }
}
