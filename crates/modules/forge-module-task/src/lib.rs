//! Optional task/jobs Module: queue, registered jobs, cron schedules, dead letters.

mod echo;
mod retention;
mod schedules;

pub use echo::EchoJob;
pub use retention::{PurgeDeadLettersJob, RETENTION_JOB_NAME};

#[cfg(feature = "postgres")]
mod pg_schedules;

pub use schedules::{MemoryScheduleStore, ScheduleFuture, ScheduleResult, ScheduleStore};

#[cfg(feature = "postgres")]
pub use pg_schedules::{
    PgScheduleStore, FIRE_LEDGER_SCHEMA_SQL as PG_SCHEDULE_FIRES_SCHEMA_SQL,
    SCHEMA_SQL as PG_SCHEDULES_SCHEMA_SQL,
};

use forge_admin_runtime::{append_audit, i18n_map, AdminResourceSpec, MenuSeed, SharedAudit};
use forge_auth::CurrentUser;
use forge_jobs::{
    parse_timezone, CronSchedule, JobActor, JobEnvelope, JobPrincipal, JobQueue, JobRegistry,
    ScheduleSpec,
};
use forge_kernel::core::permissions_grant;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Router, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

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
    queue: Arc<dyn JobQueue>,
    registry: Arc<JobRegistry>,
    schedules: Arc<dyn ScheduleStore>,
    recent: Arc<Mutex<Vec<JobEnvelope>>>,
    scheduler_failures: Arc<Mutex<Vec<SchedulerFailure>>>,
}

impl JobAdminState {
    pub fn new(
        queue: Arc<dyn JobQueue>,
        registry: Arc<JobRegistry>,
        schedules: Arc<dyn ScheduleStore>,
    ) -> Self {
        Self {
            queue,
            registry,
            schedules,
            recent: Arc::new(Mutex::new(Vec::new())),
            scheduler_failures: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn queue(&self) -> Arc<dyn JobQueue> {
        self.queue.clone()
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

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

#[derive(Deserialize)]
struct EnqueueIn {
    name: String,
    payload: Option<Value>,
}

async fn list_jobs(
    user: CurrentUser,
    Inject(admin): Inject<SharedJobAdmin>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    let recent = admin.recent.lock().expect("poison").clone();
    let backlog = admin
        .queue
        .stats()
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    let dead = admin
        .queue
        .dead_letters()
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    let schedules = admin.schedules.list().await.map_err(WebError::Internal)?;
    let scheduler_failures = admin.scheduler_failures.lock().expect("poison").clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let schedules_out: Vec<Value> = schedules
        .into_iter()
        .map(|s| {
            let next_run_unix = s.next_after(now, 7 * 24 * 60).ok().flatten();
            json!({
                "id": s.id,
                "job": s.job,
                "cron": s.cron,
                "payload": s.payload,
                "enabled": s.enabled,
                "timezone": s.timezone,
                "next_run_unix": next_run_unix,
            })
        })
        .collect();
    let definitions: Vec<Value> = admin
        .registry
        .definitions()
        .into_iter()
        .map(|d| {
            json!({
                "name": d.name,
                "permission": d.permission,
                "max_attempts": d.max_attempts,
                "retryable": d.retryable,
            })
        })
        .collect();
    Ok(Json(json!({
        "data": {
            "definitions": definitions,
            "schedules": schedules_out,
            "recent": recent,
            "backlog": backlog,
            "scheduler_failures": scheduler_failures,
            "dead_letters": dead.iter().map(|d| json!({
                "envelope": d.envelope,
                "message": d.error,
            })).collect::<Vec<_>>(),
        }
    })))
}

async fn enqueue_job(
    user: CurrentUser,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
    Json(input): Json<EnqueueIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    // Reject unknown job names and per-job permission failures before enqueue.
    let principal = JobPrincipal {
        identity: user.identity.clone(),
        permissions: user.user.permissions.clone(),
    };
    let decision = admin.registry.can_enqueue(&principal, &input.name);
    if !decision.allowed() {
        return Err(WebError::Forbidden(decision.reason_code.into()));
    }
    let attrs = user
        .identity
        .attrs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let envelope =
        JobEnvelope::new(input.name, input.payload.unwrap_or(json!({}))).with_actor(JobActor {
            user_id: Some(user.user.id.clone()),
            entry: user.identity.entry.as_ref().map(|e| e.0.clone()),
            permissions: user.user.permissions.clone(),
            perm_version: user.user.perm_version,
            attrs,
        });
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.jobs",
        Some(&envelope.id),
        "enqueue",
        None,
        None,
    )
    .await?;
    admin
        .queue
        .enqueue(envelope.clone())
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    {
        let mut g = admin.recent.lock().expect("poison");
        g.insert(0, envelope.clone());
        g.truncate(100);
    }
    Ok(Json(json!({ "data": envelope })))
}

#[derive(Deserialize)]
struct ScheduleWrite {
    id: Option<String>,
    job: String,
    cron: String,
    payload: Option<Value>,
    enabled: Option<bool>,
    timezone: Option<String>,
}

fn build_schedule(
    admin: &JobAdminState,
    id: String,
    input: ScheduleWrite,
) -> Result<ScheduleSpec, WebError> {
    if admin.registry.get(&input.job).is_none() {
        return Err(WebError::BadRequest("unknown job".into()));
    }
    CronSchedule::parse(&input.cron).map_err(WebError::BadRequest)?;
    let timezone = input
        .timezone
        .unwrap_or_else(|| "UTC".into())
        .trim()
        .to_string();
    parse_timezone(&timezone).map_err(WebError::BadRequest)?;
    Ok(ScheduleSpec {
        id,
        job: input.job,
        cron: input.cron,
        payload: input.payload.unwrap_or_else(|| json!({})),
        enabled: input.enabled.unwrap_or(true),
        timezone,
    })
}

async fn list_schedules(
    user: CurrentUser,
    Inject(admin): Inject<SharedJobAdmin>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    let rows = admin.schedules.list().await.map_err(WebError::Internal)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let data: Vec<Value> = rows
        .into_iter()
        .map(|s| {
            let next_run_unix = s.next_after(now, 7 * 24 * 60).ok().flatten();
            json!({
                "id": s.id,
                "job": s.job,
                "cron": s.cron,
                "payload": s.payload,
                "enabled": s.enabled,
                "timezone": s.timezone,
                "next_run_unix": next_run_unix,
            })
        })
        .collect();
    let total = data.len();
    Ok(Json(json!({ "data": data, "total": total })))
}

async fn create_schedule(
    user: CurrentUser,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
    Json(input): Json<ScheduleWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    let id = input
        .id
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let spec = build_schedule(&admin, id, input)?;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&spec.id),
        "save",
        None,
        serde_json::to_value(&spec).ok(),
    )
    .await?;
    admin
        .schedules
        .save(spec.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": spec })))
}

async fn update_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
    Json(input): Json<ScheduleWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    let spec = build_schedule(&admin, id, input)?;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&spec.id),
        "save",
        None,
        serde_json::to_value(&spec).ok(),
    )
    .await?;
    admin
        .schedules
        .save(spec.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": spec })))
}

async fn delete_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&id),
        "delete",
        None,
        None,
    )
    .await?;
    admin
        .schedules
        .delete(id)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

async fn requeue_dead(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    let envelope = admin
        .queue
        .requeue_dead_letter(&id)
        .await
        .map_err(|e| match e {
            forge_jobs::JobError::Denied(code) => WebError::Forbidden(code.into()),
            other => WebError::BadRequest(other.to_string()),
        })?;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.jobs",
        Some(&envelope.id),
        "requeue",
        None,
        None,
    )
    .await?;
    {
        let mut g = admin.recent.lock().expect("poison");
        g.insert(0, envelope.clone());
        g.truncate(100);
    }
    Ok(Json(json!({ "data": envelope })))
}

async fn discard_dead(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    admin
        .queue
        .discard_dead_letter(&id)
        .await
        .map_err(|e| match e {
            forge_jobs::JobError::Denied(code) => WebError::Forbidden(code.into()),
            other => WebError::BadRequest(other.to_string()),
        })?;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.jobs",
        Some(&id),
        "discard",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn set_schedule_enabled(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
    enabled: bool,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.schedule")?;
    let mut spec = admin
        .schedules
        .get(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("schedule not found".into()))?;
    spec.enabled = enabled;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&spec.id),
        if enabled { "resume" } else { "pause" },
        None,
        serde_json::to_value(&spec).ok(),
    )
    .await?;
    admin
        .schedules
        .save(spec.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": spec })))
}

async fn pause_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    set_schedule_enabled(user, Path(id), Inject(admin), Inject(audit), false).await
}

async fn resume_schedule(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    set_schedule_enabled(user, Path(id), Inject(admin), Inject(audit), true).await
}

#[derive(Deserialize)]
struct PreviewIn {
    cron: String,
    timezone: Option<String>,
    /// Unix seconds to start search from (default: now).
    from_unix: Option<u64>,
}

async fn preview_schedule(
    user: CurrentUser,
    Json(input): Json<PreviewIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    CronSchedule::parse(&input.cron).map_err(WebError::BadRequest)?;
    let timezone = input
        .timezone
        .unwrap_or_else(|| "UTC".into())
        .trim()
        .to_string();
    parse_timezone(&timezone).map_err(WebError::BadRequest)?;
    let from = input.from_unix.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    });
    let spec = ScheduleSpec {
        id: "preview".into(),
        job: "preview".into(),
        cron: input.cron,
        payload: json!({}),
        enabled: true,
        timezone,
    };
    let next_run_unix = spec
        .next_after(from, 7 * 24 * 60)
        .map_err(WebError::BadRequest)?;
    Ok(Json(json!({ "data": { "next_run_unix": next_run_unix } })))
}

async fn run_schedule_now(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    let spec = admin
        .schedules
        .get(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("schedule not found".into()))?;
    if admin.registry.get(&spec.job).is_none() {
        return Err(WebError::BadRequest("unknown job".into()));
    }
    let principal = JobPrincipal {
        identity: user.identity.clone(),
        permissions: user.user.permissions.clone(),
    };
    let decision = admin.registry.can_enqueue(&principal, &spec.job);
    if !decision.allowed() {
        return Err(WebError::Forbidden(decision.reason_code.into()));
    }
    let attrs = user
        .identity
        .attrs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let envelope = JobEnvelope::new(spec.job.clone(), spec.payload.clone()).with_actor(JobActor {
        user_id: Some(user.user.id.clone()),
        entry: user.identity.entry.as_ref().map(|e| e.0.clone()),
        permissions: user.user.permissions.clone(),
        perm_version: user.user.perm_version,
        attrs,
    });
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.schedules",
        Some(&spec.id),
        "run_now",
        None,
        serde_json::to_value(&envelope).ok(),
    )
    .await?;
    admin
        .queue
        .enqueue(envelope.clone())
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    {
        let mut g = admin.recent.lock().expect("poison");
        g.insert(0, envelope.clone());
        g.truncate(100);
    }
    Ok(Json(json!({ "data": envelope })))
}

#[derive(Deserialize)]
struct PurgeIn {
    /// Drop dead letters older than this many seconds (default 30 days).
    older_than_secs: Option<u64>,
}

async fn purge_dead_letters(
    user: CurrentUser,
    Inject(admin): Inject<SharedJobAdmin>,
    Inject(audit): Inject<SharedAudit>,
    Json(input): Json<PurgeIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    let older = input.older_than_secs.unwrap_or(30 * 24 * 3600);
    let purged = admin
        .queue
        .purge_dead_letters(older)
        .await
        .map_err(|e| match e {
            forge_jobs::JobError::Denied(code) => WebError::Forbidden(code.into()),
            other => WebError::Internal(other.to_string()),
        })?;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "task.jobs",
        None,
        "purge_dead",
        None,
        Some(json!({ "older_than_secs": older, "purged": purged })),
    )
    .await?;
    Ok(Json(json!({ "ok": true, "purged": purged })))
}

/// HTTP routes (contributed via [`TaskModule::register`]; also used by OpenAPI checks).
fn routes() -> Router {
    Router::new()
        .get("/admin/jobs", HandlerFn::new(list_jobs))
        .post("/admin/jobs", HandlerFnBody::new(enqueue_job))
        .post(
            "/admin/jobs/dead/{id}/requeue",
            HandlerFn::new(requeue_dead),
        )
        .delete("/admin/jobs/dead/{id}", HandlerFn::new(discard_dead))
        .post(
            "/admin/jobs/dead/purge",
            HandlerFnBody::new(purge_dead_letters),
        )
        .get("/admin/job-schedules", HandlerFn::new(list_schedules))
        .post("/admin/job-schedules", HandlerFnBody::new(create_schedule))
        .put(
            "/admin/job-schedules/{id}",
            HandlerFnBody::new(update_schedule),
        )
        .delete("/admin/job-schedules/{id}", HandlerFn::new(delete_schedule))
        .post(
            "/admin/job-schedules/{id}/pause",
            HandlerFn::new(pause_schedule),
        )
        .post(
            "/admin/job-schedules/{id}/resume",
            HandlerFn::new(resume_schedule),
        )
        .post(
            "/admin/job-schedules/{id}/run-now",
            HandlerFn::new(run_schedule_now),
        )
        .post(
            "/admin/job-schedules/preview",
            HandlerFnBody::new(preview_schedule),
        )
}

pub struct TaskModule;

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    // No hard require on admin.system so Profile `worker` can mount task alone.
    ModuleDescriptor::new(MODULE_ID)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("admin.task")
        .provides("jobs.queue")
}

forge_kernel::forge_module_registration!(MODULE_ID, catalog_descriptor, |_| Ok(
    std::sync::Arc::new(TaskModule) as std::sync::Arc<dyn Module>
));

fn permission_codes() -> Vec<&'static str> {
    vec!["task.access", "task.enqueue", "task.run", "task.schedule"]
}

fn menu_seeds() -> Vec<MenuSeed> {
    vec![MenuSeed {
        id: "ops.jobs".into(),
        parent_id: Some("ops".into()),
        title: "任务队列".into(),
        title_i18n: i18n_map("任务队列", "Jobs"),
        path: Some("/ops/jobs".into()),
        component_key: Some("ops.jobs".into()),
        permission: Some("task.access".into()),
        menu_type: "menu".into(),
        sort: 1,
        owner_id: MODULE_ID.into(),
    }]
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

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        use crate::EchoJob;
        use forge_admin_runtime::{
            AdminResourceContribution, MenuContribution, MigrationContribution,
            PermissionContribution,
        };
        use forge_jobs::{JobDefinition, JobHandlerContribution};
        use forge_web::RouterContribution;
        use std::sync::Arc;

        registrar.contribute_merge(MigrationContribution::owner(MODULE_ID), |dst, src| {
            dst.merge(src)
        })?;
        registrar.contribute_merge(
            JobHandlerContribution::single(
                JobDefinition::new("demo.echo").permission("task.run"),
                Arc::new(EchoJob),
            ),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(MenuContribution::from_seeds(menu_seeds()), |dst, src| {
            dst.merge(src)
        })?;
        registrar.contribute_merge(
            PermissionContribution::from_codes(permission_codes()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            AdminResourceContribution::from_resources(audit_resources()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(RouterContribution::from_router(routes()), |dst, src| {
            dst.merge(src)
        })?;
        Ok(())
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
