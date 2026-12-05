//! API key management (self-service + system.apikey.manage).

use super::{require_perm, SharedUsers};
use crate::enterprise_auth::SharedApiKeys;
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_web::{Inject, Json, Path, WebError};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub(super) struct IssueIn {
    scopes: Vec<String>,
    expires_at: Option<u64>,
    /// Optional actor override (requires system.apikey.manage).
    actor: Option<String>,
}

fn can_manage_others(user: &CurrentUser) -> bool {
    permissions_grant(
        user.user.permissions.iter().map(|s| s.as_str()),
        "system.apikey.manage",
    ) || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
}

pub(super) async fn list_keys(
    user: CurrentUser,
    Inject(keys): Inject<SharedApiKeys>,
) -> Result<Json<Value>, WebError> {
    let rows = keys
        .list_for_actor(&user.user.id)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": rows.iter().map(|m| json!({
            "id": m.id,
            "actor": m.actor,
            "scopes": m.scopes,
            "expires_at": m.expires_at,
            "last_used_at": m.last_used_at,
        })).collect::<Vec<_>>(),
    })))
}

pub(super) async fn issue_key(
    user: CurrentUser,
    Inject(keys): Inject<SharedApiKeys>,
    Inject(users): Inject<SharedUsers>,
    Json(input): Json<IssueIn>,
) -> Result<Json<Value>, WebError> {
    let actor = if let Some(other) = input.actor.as_deref() {
        require_perm(&user, "system.apikey.manage")?;
        other.to_string()
    } else {
        user.user.id.clone()
    };
    // Scopes must be a subset of the actor's permissions (or *).
    let account = users
        .find_by_id(&actor)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    let has_star = permissions_grant(account.permissions.iter().map(|s| s.as_str()), "*");
    for scope in &input.scopes {
        if scope.is_empty() {
            return Err(WebError::BadRequest("empty scope".into()));
        }
        if !has_star
            && !permissions_grant(account.permissions.iter().map(|s| s.as_str()), scope)
        {
            return Err(WebError::Forbidden(format!("scope not held: {scope}")));
        }
    }
    let issued = keys
        .issue(&actor, input.scopes, input.expires_at)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "plaintext": issued.plaintext,
        "data": {
            "id": issued.metadata.id,
            "actor": issued.metadata.actor,
            "scopes": issued.metadata.scopes,
            "expires_at": issued.metadata.expires_at,
        }
    })))
}

pub(super) async fn revoke_key(
    user: CurrentUser,
    Inject(keys): Inject<SharedApiKeys>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let actor_filter = if can_manage_others(&user) {
        None
    } else {
        Some(user.user.id.as_str())
    };
    keys.revoke(&id, actor_filter)
        .await
        .map_err(WebError::BadRequest)?;
    Ok(Json(json!({ "ok": true })))
}
