//! Activation ticket redemption and admin resend (design §5.1 / Task 36).

use super::{SharedHasher, SharedInvalidation, SharedUsers};
use crate::platform_invite::SharedPlatformInviteLedger;
use axum::extract::{Path, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};

const INVITE_PERM: &str = "platform.users.invite";
const INVITE_TTL_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Deserialize)]
pub(super) struct ActivationAcceptBody {
    pub token: String,
    #[serde(alias = "new_password")]
    pub password: String,
}

pub(super) async fn activation_accept(
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(invites): State<SharedPlatformInviteLedger>,
    State(invalidation): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    Json(body): Json<ActivationAcceptBody>,
) -> Result<Json<Value>, WebError> {
    if body.password.trim().len() < 8 {
        return Err(WebError::BadRequest("password_too_short".into()));
    }
    let token = invites
        .redeem_activation(body.token.trim())
        .await
        .map_err(|code| {
            if code.contains("expired") {
                WebError::BadRequest("invitation_expired".into())
            } else {
                WebError::BadRequest("invitation_invalid".into())
            }
        })?;
    let user_id = token
        .user_id
        .clone()
        .ok_or_else(|| WebError::BadRequest("invitation_invalid".into()))?;
    let mut account = users
        .find_by_id(&user_id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    if account.deleted {
        return Err(WebError::BadRequest("account_inactive".into()));
    }
    let email = account.attrs.get("email").map(str::to_string);
    if let Some(email) = email.as_deref() {
        if email.trim().to_lowercase() != token.email {
            return Err(WebError::Forbidden("invitation.identity".into()));
        }
    }
    account.password = hasher.hash(&body.password).map_err(WebError::from)?;
    account.attrs.remove("pending_activation");
    account.attrs.remove("must_change_password");
    account.perm_version = account.perm_version.saturating_add(1);
    users.save(account.clone()).await.map_err(WebError::from)?;
    let _ = invalidation.revoke_user_sessions(&account.id).await;
    append_audit(
        &*audit,
        Some(&account.id),
        "system.users",
        Some(&account.id),
        "activation.accept",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({
        "data": { "ok": true, "user_id": account.id }
    })))
}

pub(super) async fn resend_activation(
    user: CurrentUser,
    Path(id): Path<String>,
    State(users): State<SharedUsers>,
    State(invites): State<SharedPlatformInviteLedger>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    super::require_perm(&user, INVITE_PERM)?;
    super::tenants::require_platform_console(&user)?;
    let account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    if account.deleted {
        return Err(WebError::BadRequest("account_inactive".into()));
    }
    let email = account
        .attrs
        .get("email")
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty() && v.contains('@'))
        .ok_or_else(|| WebError::BadRequest("invalid_email".into()))?;
    let issued = invites
        .resend_activation(
            &email,
            &account.id,
            Some(forge_auth::unix_now().saturating_add(INVITE_TTL_SECS)),
        )
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.users",
        Some(&account.id),
        "activation.resend",
        None,
        Some(json!({ "email": email, "invitation_id": issued.token.id })),
    )
    .await?;
    Ok(Json(json!({
        "data": { "ok": true, "invitation_id": issued.token.id }
    })))
}

