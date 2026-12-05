//! `POST /admin/runs` — durable agent run trigger (feature `agent-run`).

use forge_auth::CurrentUser;
use forge_run::{RunId, RunTrigger, TriggerError, TriggerRequest};
use forge_web::{Inject, Json, WebError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::future::Future;
use std::pin::Pin;

pub type RunFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

pub trait RunExecutor: Send + Sync {
    fn execute<'a>(&'a self, id: &'a RunId, kind: &'a str) -> RunFuture<'a>;
    fn approve<'a>(&'a self, id: &'a RunId) -> RunFuture<'a>;
    fn reject<'a>(&'a self, id: &'a RunId, reason: &'a str) -> RunFuture<'a>;
}

#[derive(Clone)]
pub struct RunsGateway {
    pub trigger: std::sync::Arc<RunTrigger>,
    /// Permission required to start runs (deny by default when empty check fails).
    pub required_permission: String,
    /// Kinds with an executor wired by the host. Empty fails closed.
    pub supported_kinds: Vec<String>,
    pub executor: Option<std::sync::Arc<dyn RunExecutor>>,
}

impl RunsGateway {
    pub async fn execute_triggered(&self, id: &RunId, kind: &str) -> Result<(), String> {
        let executor = self
            .executor
            .as_ref()
            .ok_or_else(|| format!("run kind `{kind}` has no configured executor"))?;
        executor.execute(id, kind).await
    }
}

#[derive(Debug, Deserialize)]
pub struct StartRunBody {
    pub kind: String,
    #[serde(default)]
    pub input: serde_json::Value,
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
    Inject(gateway): Inject<RunsGateway>,
    Json(body): Json<StartRunBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    if !gateway.required_permission.is_empty()
        && !user
            .user
            .permissions
            .iter()
            .any(|p| p == &gateway.required_permission)
    {
        return Err(WebError::Forbidden("runs.create required".into()));
    }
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
    let result = gateway
        .trigger
        .trigger(TriggerRequest {
            kind: body.kind,
            input: body.input,
            dedupe_key: body.dedupe_key,
            created_by: user.identity.clone(),
            tenant: None,
        })
        .map_err(|e| match e {
            TriggerError::Disabled => WebError::NotFound,
            TriggerError::Forbidden => WebError::Forbidden("forbidden".into()),
            TriggerError::Invalid(m) => WebError::BadRequest(m),
            TriggerError::Store(s) => WebError::Internal(s.to_string()),
        })?;
    if result.created {
        gateway
            .execute_triggered(&result.run_id, &kind)
            .await
            .map_err(WebError::Internal)?;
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
    forge_web::Path(id): forge_web::Path<String>,
    Inject(gateway): Inject<RunsGateway>,
    Json(body): Json<ReviewRunBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    if !gateway.required_permission.is_empty()
        && !user
            .user
            .permissions
            .iter()
            .any(|permission| permission == &gateway.required_permission)
    {
        return Err(WebError::Forbidden("runs.create required".into()));
    }
    let executor = gateway
        .executor
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("no run executor configured".into()))?;
    let run_id = RunId(id);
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
