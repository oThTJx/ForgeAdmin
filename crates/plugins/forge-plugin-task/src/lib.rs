//! Optional task/jobs plugin: queue, registered jobs, cron schedules, dead letters.

mod schedules;

#[cfg(feature = "postgres")]
mod pg_schedules;

pub use schedules::{MemoryScheduleStore, ScheduleFuture, ScheduleResult, ScheduleStore};

#[cfg(feature = "postgres")]
pub use pg_schedules::{
    PgScheduleStore, FIRE_LEDGER_SCHEMA_SQL as PG_SCHEDULE_FIRES_SCHEMA_SQL,
    SCHEMA_SQL as PG_SCHEDULES_SCHEMA_SQL,
};

use forge_auth::CurrentUser;
use forge_jobs::{
    CronSchedule, JobActor, JobEnvelope, JobPrincipal, JobQueue, JobRegistry, ScheduleSpec,
};
use forge_kernel::core::{permissions_grant, AuthorizationDecision};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_plugin_api::{
    append_audit, i18n_map, merge_admin_bag, ContributionDescriptor, ContributionKind, MenuSeed,
    PluginManifest, PluginModule, ResourceDefinition, SharedAudit,
};
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Router, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub const PLUGIN_ID: &str = "forge.plugin.task";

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
    match admin.registry.can_enqueue(&principal, &input.name) {
        AuthorizationDecision::Allow => {}
        AuthorizationDecision::Deny { reason_code } => {
            return Err(WebError::Forbidden(reason_code.into()));
        }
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

/// HTTP routes contributed by the task plugin (also used by host OpenAPI checks).
pub fn routes() -> Router {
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

pub struct TaskPlugin;

fn task_descriptors() -> Vec<ContributionDescriptor> {
    let mut out = vec![
        ContributionDescriptor::owned(PLUGIN_ID, ContributionKind::Menu, "ops.jobs"),
        ContributionDescriptor::owned(PLUGIN_ID, ContributionKind::Resource, "task.jobs"),
        ContributionDescriptor::owned(PLUGIN_ID, ContributionKind::Resource, "task.schedules"),
        ContributionDescriptor::owned(PLUGIN_ID, ContributionKind::Route, "GET /admin/jobs"),
    ];
    for code in ["task.access", "task.enqueue", "task.run", "task.schedule"] {
        out.push(ContributionDescriptor::owned(
            PLUGIN_ID,
            ContributionKind::Permission,
            code,
        ));
    }
    out
}

fn task_manifest() -> PluginManifest {
    let mut m = PluginManifest::native(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
    m.capabilities = vec![
        "menu".into(),
        "permission".into(),
        "resource".into(),
        "route".into(),
    ];
    m
}

impl PluginModule for TaskPlugin {
    fn manifest(&self) -> PluginManifest {
        task_manifest()
    }

    fn descriptors(&self) -> Vec<ContributionDescriptor> {
        task_descriptors()
    }
}

impl Module for TaskPlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        merge_admin_bag(registrar, |bag| {
            bag.record_contributions(task_descriptors());
            bag.push_permissions(["task.access", "task.enqueue", "task.run", "task.schedule"]);
            bag.push_audit_resource(ResourceDefinition::new("task.jobs", "task.access").fields([
                "id",
                "name",
                "attempt",
                "enqueued_by",
            ]));
            bag.push_audit_resource(
                ResourceDefinition::new("task.schedules", "task.access")
                    .fields(["id", "job", "cron", "payload", "enabled"]),
            );
            // Top-level, plugin-owned menu: a shared "ops" directory would collide
            // across optional plugins that each define it with a different permission.
            bag.push_menus([MenuSeed {
                id: "ops.jobs".into(),
                parent_id: None,
                title: "任务队列".into(),
                title_i18n: i18n_map("任务队列", "Jobs"),
                path: Some("/ops/jobs".into()),
                component_key: Some("ops.jobs".into()),
                permission: Some("task.access".into()),
                menu_type: "menu".into(),
                sort: 30,
                plugin_id: PLUGIN_ID.into(),
            }]);
            bag.merge_router(routes());
        })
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
