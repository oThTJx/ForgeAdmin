//! Approval endpoints for high-risk control-plane actions (W6 Task 51 / 7a-2).

use forge_admin_runtime::approvals::{self, map_error};
use axum::extract::{Path, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{unix_now, CurrentUser};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub(super) struct CreateApprovalIn {
    action: String,
    subject_id: String,
}

fn require_platform_admin(user: &CurrentUser) -> Result<(), WebError> {
    if user.user.is_super_admin {
        Ok(())
    } else {
        Err(WebError::Forbidden(
            "approval_platform_admin_only".into(),
        ))
    }
}

pub(super) async fn create(
    user: CurrentUser,
    State(audit): State<SharedAudit>,
    Json(body): Json<CreateApprovalIn>,
) -> Result<Json<Value>, WebError> {
    require_platform_admin(&user)?;
    if body.action.trim().is_empty() || body.subject_id.trim().is_empty() {
        return Err(WebError::BadRequest("approval_action_required".into()));
    }
    let request = approvals::global()
        .lock()
        .expect("approvals")
        .request(&body.action, &body.subject_id, &user.user.id, unix_now());
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.approvals",
        Some(&request.id),
        "approval.request",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "data": request })))
}

pub(super) async fn approve(
    user: CurrentUser,
    State(audit): State<SharedAudit>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_platform_admin(&user)?;
    let request = approvals::global()
        .lock()
        .expect("approvals")
        .approve(&id, &user.user.id, unix_now())
        .map_err(map_error)?
        .clone();
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.approvals",
        Some(&request.id),
        "approval.approve",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "data": request })))
}

pub(super) async fn reject(
    user: CurrentUser,
    State(audit): State<SharedAudit>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_platform_admin(&user)?;
    let request = approvals::global()
        .lock()
        .expect("approvals")
        .reject(&id, &user.user.id, unix_now())
        .map_err(map_error)?
        .clone();
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.approvals",
        Some(&request.id),
        "approval.reject",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "data": request })))
}
