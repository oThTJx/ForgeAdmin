//! Optional task/jobs Module: queue, registered jobs, cron schedules, dead letters.

mod echo;
mod schedules;

pub use echo::EchoJob;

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
    CronSchedule, JobActor, JobEnvelope, JobPrincipal, JobQueue, JobRegistry, ScheduleSpec,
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

#[derive(Clone)]
pub struct JobAdminState {
    queue: Arc<dyn JobQueue>,
    registry: Arc<JobRegistry>,
    schedules: Arc<dyn ScheduleStore>,
    recent: Arc<Mutex<Vec<JobEnvelope>>>,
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
        }
    }

    pub fn queue(&self) -> Arc<dyn JobQueue> {
        self.queue.clone()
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
    let dead = admin
        .queue
        .dead_letters()
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    let schedules = admin.schedules.list().await.map_err(WebError::Internal)?;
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
            "schedules": schedules,
            "recent": recent,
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
    Ok(ScheduleSpec {
        id,
        job: input.job,
        cron: input.cron,
        payload: input.payload.unwrap_or_else(|| json!({})),
        enabled: input.enabled.unwrap_or(true),
    })
}

async fn list_schedules(
    user: CurrentUser,
    Inject(admin): Inject<SharedJobAdmin>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.access")?;
    let rows = admin.schedules.list().await.map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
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
        .get("/admin/job-schedules", HandlerFn::new(list_schedules))
        .post("/admin/job-schedules", HandlerFnBody::new(create_schedule))
        .put(
            "/admin/job-schedules/{id}",
            HandlerFnBody::new(update_schedule),
        )
        .delete("/admin/job-schedules/{id}", HandlerFn::new(delete_schedule))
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
