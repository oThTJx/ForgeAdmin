//! `POST /admin/runs` — durable agent run trigger (feature `agent-run`).

use forge_auth::CurrentUser;
use forge_run::{RunTrigger, TriggerError, TriggerRequest};
use forge_web::{Inject, Json, WebError};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone)]
pub struct RunsGateway {
    pub trigger: std::sync::Arc<RunTrigger>,
    /// Permission required to start runs (deny by default when empty check fails).
    pub required_permission: String,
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
    Ok(Json(json!(StartRunResponse {
        run_id: result.run_id.0,
        created: result.created,
    })))
}
