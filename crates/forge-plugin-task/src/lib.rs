//! Optional task/jobs plugin.

use forge_auth::CurrentUser;
use forge_core::permissions_grant;
use forge_jobs::{JobActor, JobEnvelope, JobQueue, MemoryJobQueue};
use forge_module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult, ModuleShutdownContext,
};
use forge_plugin_api::{merge_admin_bag, MenuSeed};
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Router, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub const PLUGIN_ID: &str = "forge.plugin.task";

#[derive(Clone, Default)]
pub struct JobAdminState {
    queue: Arc<MemoryJobQueue>,
    recent: Arc<Mutex<Vec<JobEnvelope>>>,
}

impl JobAdminState {
    pub fn new(queue: Arc<MemoryJobQueue>) -> Self {
        Self {
            queue,
            recent: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn queue(&self) -> Arc<MemoryJobQueue> {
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
    let dead = admin.queue.dead_letters();
    Ok(Json(json!({
        "data": {
            "recent": recent,
            "dead_letters": dead.iter().map(|(e, msg)| json!({
                "envelope": e,
                "message": msg,
            })).collect::<Vec<_>>(),
        }
    })))
}

async fn enqueue_job(
    user: CurrentUser,
    Inject(admin): Inject<SharedJobAdmin>,
    Json(input): Json<EnqueueIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "task.enqueue")?;
    let attrs = user
        .identity
        .attrs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let envelope = JobEnvelope::new(input.name, input.payload.unwrap_or(json!({}))).with_actor(
        JobActor {
            user_id: Some(user.user.id.clone()),
            entry: user.identity.entry.as_ref().map(|e| e.0.clone()),
            permissions: user.user.permissions.clone(),
            perm_version: user.user.perm_version,
            attrs,
        },
    );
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

fn routes() -> Router {
    Router::new()
        .get("/admin/jobs", HandlerFn::new(list_jobs))
        .post("/admin/jobs", HandlerFnBody::new(enqueue_job))
}

pub struct TaskPlugin;

impl Module for TaskPlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        merge_admin_bag(registrar, |bag| {
            bag.push_permissions(["task.access", "task.enqueue"]);
            bag.push_menus([
                MenuSeed {
                    id: "ops".into(),
                    parent_id: None,
                    title: "运维".into(),
                    path: None,
                    component_key: None,
                    permission: Some("task.access".into()),
                    menu_type: "dir".into(),
                    sort: 30,
                    plugin_id: PLUGIN_ID.into(),
                },
                MenuSeed {
                    id: "ops.jobs".into(),
                    parent_id: Some("ops".into()),
                    title: "定时任务".into(),
                    path: Some("/ops/jobs".into()),
                    component_key: Some("ops.jobs".into()),
                    permission: Some("task.access".into()),
                    menu_type: "menu".into(),
                    sort: 31,
                    plugin_id: PLUGIN_ID.into(),
                },
            ]);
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
