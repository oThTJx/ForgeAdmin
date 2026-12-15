//! Durable agent runs operator API (feature `agent-run`).
//!
//! - `POST /admin/runs` — async start (`runs.create`)
//! - `GET /admin/runs` / `{id}` / `{id}/steps` / `{id}/artifacts`
//! - `GET /admin/runs/kinds` — contributed executable kinds (empty when no tracer Module)
//! - `POST /admin/runs/{id}/review` — approve/reject (`runs.review`, no self-approval)
//! - `POST /admin/runs/{id}/restart` — recover pending/waiting execution

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_auth::CurrentUser;
use forge_contracts::capability::{read_tenant_scope_from_identity, TenantMode};
use forge_kernel::core::permissions_grant;
use forge_run::{
    AgentRun, RunId, RunLifecycleStore, RunStatus, RunTrigger, TriggerError, TriggerRequest,
};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type RunFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

pub trait RunExecutor: Send + Sync {
    fn execute<'a>(&'a self, id: &'a RunId, kind: &'a str) -> RunFuture<'a>;
    fn approve<'a>(&'a self, id: &'a RunId) -> RunFuture<'a>;
    fn reject<'a>(&'a self, id: &'a RunId, reason: &'a str) -> RunFuture<'a>;
}

#[derive(Clone)]
pub struct RunsGateway {
    pub trigger: Arc<RunTrigger>,
    pub store: Arc<dyn RunLifecycleStore>,
    /// Permission to start / list / restart (default `runs.create`).
    pub create_permission: String,
    /// Permission to approve/reject (default `runs.review`).
    pub review_permission: String,
    /// Kinds with an executor wired by the host. Empty fails closed.
    pub supported_kinds: Vec<String>,
    pub executor: Option<Arc<dyn RunExecutor>>,
}

impl RunsGateway {
    pub async fn execute_triggered(&self, id: &RunId, kind: &str) -> Result<(), String> {
        let executor = self
            .executor
            .as_ref()
            .ok_or_else(|| format!("run kind `{kind}` has no configured executor"))?;
        executor.execute(id, kind).await
    }

    fn spawn_execute(&self, id: RunId, kind: String) {
        let gateway = self.clone();
        tokio::spawn(async move {
            if let Err(e) = gateway.execute_triggered(&id, &kind).await {
                tracing::warn!(run_id = %id.0, kind = %kind, error = %e, "async run execute failed");
            }
        });
    }
}

fn user_grants(user: &CurrentUser, required: &str) -> bool {
    if required.is_empty() {
        return true;
    }
    permissions_grant(user.user.permissions.iter().map(String::as_str), required)
}

fn require_create(user: &CurrentUser, gateway: &RunsGateway) -> Result<(), WebError> {
    if user_grants(user, &gateway.create_permission) {
        Ok(())
    } else {
        Err(WebError::Forbidden("runs.create required".into()))
    }
}

fn require_review(user: &CurrentUser, gateway: &RunsGateway) -> Result<(), WebError> {
    if user_grants(user, &gateway.review_permission) {
        Ok(())
    } else {
        Err(WebError::Forbidden("runs.review required".into()))
    }
}

fn status_value(status: RunStatus) -> Value {
    serde_json::to_value(status).unwrap_or_else(|_| json!("unknown"))
}

fn run_json(run: &AgentRun) -> Value {
    json!({
        "id": run.id.0,
        "kind": run.kind,
        "status": status_value(run.status),
        "input": run.input,
        "current_step": run.current_step,
        "artifacts": run.artifacts,
        "created_by": run.created_by.user_id,
        "tenant": run.tenant.as_ref().map(|t| t.as_str()),
        "last_checkpoint": run.last_checkpoint,
    })
}

#[derive(Debug, Deserialize)]
pub struct StartRunBody {
    pub kind: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub dedupe_key: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StartRunResponse {
    pub run_id: String,
    pub created: bool,
}

pub async fn start_run(
    user: CurrentUser,
    State(gateway): State<RunsGateway>,
    Json(body): Json<StartRunBody>,
) -> Result<Json<Value>, WebError> {
    require_create(&user, &gateway)?;
    if !gateway
        .supported_kinds
        .iter()
        .any(|kind| kind == &body.kind)
    {
        return Err(WebError::Unavailable(format!(
            "run kind `{}` has no configured executor",
            body.kind
        )));
    }
    let kind = body.kind.clone();
    // Interim until RunsGateway carries host TenantMode (Task 3): honor claim
    // when present, else stamp default.
    let mode = if forge_kernel::core::identity_tenant(&user.identity).is_some() {
        TenantMode::Multi
    } else {
        TenantMode::Single
    };
    let tenant = read_tenant_scope_from_identity(&user.identity, mode)
        .map_err(WebError::BadRequest)?
        .as_tenant_id()
        .cloned();
    let result = gateway
        .trigger
        .trigger(TriggerRequest {
            kind: body.kind,
            input: body.input,
            dedupe_key: body.dedupe_key,
            created_by: user.identity.clone(),
            tenant,
        })
        .map_err(|e| match e {
            TriggerError::Disabled => WebError::NotFound,
            TriggerError::Forbidden => WebError::Forbidden("forbidden".into()),
            TriggerError::Invalid(m) => WebError::BadRequest(m),
            TriggerError::Store(s) => WebError::Internal(s.to_string()),
        })?;
    // Async start: never block the HTTP request on long-running execution.
    if result.created {
        gateway.spawn_execute(result.run_id.clone(), kind);
    }
    Ok(Json(json!(StartRunResponse {
        run_id: result.run_id.0,
        created: result.created,
    })))
}

#[derive(Debug, Deserialize)]
pub struct ReviewRunBody {
    pub decision: String,
    #[serde(default)]
    pub reason: Option<String>,
}

pub async fn review_run(
    user: CurrentUser,
    Path(id): Path<String>,
    State(gateway): State<RunsGateway>,
    Json(body): Json<ReviewRunBody>,
) -> Result<Json<Value>, WebError> {
    require_review(&user, &gateway)?;
    let executor = gateway
        .executor
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("no run executor configured".into()))?;
    let run_id = RunId(id);
    let run = gateway.store.load(&run_id).map_err(|e| match e {
        forge_run::RunError::NotFound => WebError::NotFound,
        other => WebError::Internal(other.to_string()),
    })?;
    if run
        .created_by
        .user_id
        .as_deref()
        .is_some_and(|uid| uid == user.user.id)
    {
        return Err(WebError::Forbidden("self_approval_forbidden".into()));
    }
    match body.decision.as_str() {
        "approve" => executor
            .approve(&run_id)
            .await
            .map_err(WebError::Internal)?,
        "reject" => executor
            .reject(
                &run_id,
                body.reason.as_deref().unwrap_or("rejected by reviewer"),
            )
            .await
            .map_err(WebError::Internal)?,
        _ => {
            return Err(WebError::BadRequest(
                "decision must be approve or reject".into(),
            ))
        }
    }
    Ok(Json(json!({"ok": true, "run_id": run_id.0})))
}

pub async fn list_runs(
    user: CurrentUser,
    State(gateway): State<RunsGateway>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_create(&user, &gateway)?;
    let page = forge_admin_runtime::parse_page_request(&params, 50, 200)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let status_filter = params.get("status").cloned();
    let mut filtered = Vec::new();
    for id in gateway.store.list_ids() {
        let Ok(run) = gateway.store.load(&id) else {
            continue;
        };
        if let Some(want) = &status_filter {
            if status_value(run.status).as_str() != Some(want.as_str()) {
                continue;
            }
        }
        filtered.push(run_json(&run));
    }
    let total = filtered.len() as u64;
    let items: Vec<Value> = filtered
        .into_iter()
        .skip(page.offset() as usize)
        .take(page.page_size as usize)
        .collect();
    Ok(Json(json!({
        "data": items,
        "total": total,
        "page": page.page,
        "pageSize": page.page_size,
    })))
}

/// Executable run kinds contributed by enabled Modules (fail-closed when empty).
pub async fn list_run_kinds(
    user: CurrentUser,
    State(gateway): State<RunsGateway>,
) -> Result<Json<Value>, WebError> {
    require_create(&user, &gateway)?;
    Ok(Json(json!({
        "data": gateway.supported_kinds,
        "total": gateway.supported_kinds.len(),
    })))
}

pub async fn get_run(
    user: CurrentUser,
    Path(id): Path<String>,
    State(gateway): State<RunsGateway>,
) -> Result<Json<Value>, WebError> {
    require_create(&user, &gateway)?;
    let run = gateway.store.load(&RunId(id)).map_err(|e| match e {
        forge_run::RunError::NotFound => WebError::NotFound,
        other => WebError::Internal(other.to_string()),
    })?;
    Ok(Json(json!({ "data": run_json(&run) })))
}

pub async fn get_run_steps(
    user: CurrentUser,
    Path(id): Path<String>,
    State(gateway): State<RunsGateway>,
) -> Result<Json<Value>, WebError> {
    require_create(&user, &gateway)?;
    let run = gateway.store.load(&RunId(id)).map_err(|e| match e {
        forge_run::RunError::NotFound => WebError::NotFound,
        other => WebError::Internal(other.to_string()),
    })?;
    Ok(Json(json!({
        "data": [{
            "index": run.current_step,
            "checkpoint": run.last_checkpoint,
            "status": status_value(run.status),
        }]
    })))
}

pub async fn get_run_artifacts(
    user: CurrentUser,
    Path(id): Path<String>,
    State(gateway): State<RunsGateway>,
) -> Result<Json<Value>, WebError> {
    require_create(&user, &gateway)?;
    let run = gateway.store.load(&RunId(id)).map_err(|e| match e {
        forge_run::RunError::NotFound => WebError::NotFound,
        other => WebError::Internal(other.to_string()),
    })?;
    Ok(Json(json!({ "data": run.artifacts })))
}

pub async fn restart_run(
    user: CurrentUser,
    Path(id): Path<String>,
    State(gateway): State<RunsGateway>,
) -> Result<Json<Value>, WebError> {
    require_create(&user, &gateway)?;
    let run_id = RunId(id);
    let run = gateway.store.load(&run_id).map_err(|e| match e {
        forge_run::RunError::NotFound => WebError::NotFound,
        other => WebError::Internal(other.to_string()),
    })?;
    match run.status {
        RunStatus::Pending | RunStatus::Running | RunStatus::WaitingReview | RunStatus::Failed => {}
        RunStatus::Succeeded | RunStatus::Cancelled => {
            return Err(WebError::Conflict(format!(
                "cannot restart terminal status {:?}",
                run.status
            )));
        }
    }
    gateway.spawn_execute(run_id.clone(), run.kind.clone());
    Ok(Json(json!({ "ok": true, "run_id": run_id.0 })))
}

/// Protected durable-run operator routes (state already applied).
pub fn protected_routes(gateway: RunsGateway) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/runs")
        .route(Method::POST, "/admin/runs")
        .route(Method::GET, "/admin/runs/kinds")
        .route(Method::GET, "/admin/runs/{id}")
        .route(Method::GET, "/admin/runs/{id}/steps")
        .route(Method::GET, "/admin/runs/{id}/artifacts")
        .route(Method::POST, "/admin/runs/{id}/review")
        .route(Method::POST, "/admin/runs/{id}/restart");
    let router = Router::new()
        .route("/admin/runs", get(list_runs).post(start_run))
        .route("/admin/runs/kinds", get(list_run_kinds))
        .route("/admin/runs/{id}", get(get_run))
        .route("/admin/runs/{id}/steps", get(get_run_steps))
        .route("/admin/runs/{id}/artifacts", get(get_run_artifacts))
        .route("/admin/runs/{id}/review", post(review_run))
        .route("/admin/runs/{id}/restart", post(restart_run))
        .with_state(gateway);
    RouterContribution::new(router, catalog)
}

#[cfg(feature = "module-case-analysis")]
impl RunExecutor for forge_module_case_analysis::CaseAnalysisTracer {
    fn execute<'a>(&'a self, id: &'a RunId, kind: &'a str) -> RunFuture<'a> {
        Box::pin(async move {
            if kind != forge_module_case_analysis::RUN_KIND {
                return Err(format!("unsupported run kind `{kind}`"));
            }
            self.execute(id).await
        })
    }

    fn approve<'a>(&'a self, id: &'a RunId) -> RunFuture<'a> {
        Box::pin(async move { self.approve_and_finalize(id).await })
    }

    fn reject<'a>(&'a self, id: &'a RunId, reason: &'a str) -> RunFuture<'a> {
        Box::pin(async move {
            self.reject(id, reason)
                .map(|_| ())
                .map_err(|error| error.to_string())
        })
    }
}
