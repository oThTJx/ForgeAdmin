//! Support impersonation endpoints (W6 Task 50 / 6b-2).

use super::{SecureSessionCookie, SharedCatalog, SharedSessions};
use crate::impersonation::{plan_end, plan_start, ImpersonationRequest};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{
    new_session_id, set_session_cookie, unix_now, CurrentUser, SessionRecord, TenantBinding,
};
use forge_web_axum::WebError;
use http::StatusCode;
use serde_json::{json, Value};

const ENTRY: &str = "admin";
const SESSION_TTL_SECS: u64 = 12 * 60 * 60;

fn with_cookie(status: StatusCode, body: Value, cookie: http::HeaderValue) -> Response {
    let mut response = (status, Json(body)).into_response();
    response.headers_mut().append(http::header::SET_COOKIE, cookie);
    response
}

pub(super) async fn start(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(sessions): State<SharedSessions>,
    State(audit): State<SharedAudit>,
    State(cookie): State<SecureSessionCookie>,
    Json(request): Json<ImpersonationRequest>,
) -> Result<Response, WebError> {
    let now = unix_now();
    let plan = plan_start(&user.user.id, user.user.is_super_admin, &request, now)?;
    let tenant_id = plan
        .binding
        .as_tenant_id()
        .unwrap_or_default()
        .to_string();
    if catalog
        .get_tenant(tenant_id.clone())
        .await
        .map_err(WebError::Internal)?
        .is_none()
    {
        return Err(WebError::BadRequest(
            "impersonation_tenant_unknown".into(),
        ));
    }
    // Audit before the session exists: a failed write must not grant access.
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.impersonation",
        Some(&tenant_id),
        plan.audit.action,
        None,
        None,
    )
    .await?;
    let session = SessionRecord::build(
        new_session_id(),
        user.user.id.clone(),
        user.user.permissions.clone(),
        user.user.perm_version,
        Some(ENTRY.into()),
        now,
        Some(now + SESSION_TTL_SECS),
        plan.binding,
        None,
    )
    .map_err(WebError::BadRequest)?
    .with_impersonation(plan.grant.clone())
    .map_err(WebError::BadRequest)?;
    sessions
        .create(session.clone())
        .await
        .map_err(WebError::from)?;
    sessions
        .delete(&user.session_id)
        .await
        .map_err(WebError::from)?;
    Ok(with_cookie(
        StatusCode::OK,
        json!({
            "ok": true,
            "impersonating": true,
            "tenant": tenant_id,
            "read_only": plan.audit.read_only,
            "expires_at": session.expires_at_unix,
        }),
        set_session_cookie(&session.session_id, SESSION_TTL_SECS, cookie.0),
    ))
}

pub(super) async fn end(
    user: CurrentUser,
    State(sessions): State<SharedSessions>,
    State(audit): State<SharedAudit>,
    State(cookie): State<SecureSessionCookie>,
) -> Result<Response, WebError> {
    let current = sessions
        .get(&user.session_id)
        .await
        .map_err(WebError::from)?
        .ok_or_else(|| WebError::Unauthorized("session missing".into()))?;
    let Some(grant) = current.impersonation.clone() else {
        return Err(WebError::BadRequest("not_impersonating".into()));
    };
    append_audit(
        &*audit,
        Some(&grant.actor_user_id),
        "system.impersonation",
        Some(&grant.tenant_id),
        plan_end(&grant).action,
        None,
        None,
    )
    .await?;
    sessions
        .delete(&user.session_id)
        .await
        .map_err(WebError::from)?;
    let now = unix_now();
    let control = SessionRecord::build(
        new_session_id(),
        user.user.id.clone(),
        user.user.permissions.clone(),
        user.user.perm_version,
        Some(ENTRY.into()),
        now,
        Some(now + SESSION_TTL_SECS),
        TenantBinding::Global,
        None,
    )
    .map_err(WebError::BadRequest)?
    .with_mfa_verified(current.mfa_verified);
    sessions
        .create(control.clone())
        .await
        .map_err(WebError::from)?;
    Ok(with_cookie(
        StatusCode::OK,
        json!({ "ok": true, "impersonating": false }),
        set_session_cookie(&control.session_id, SESSION_TTL_SECS, cookie.0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{CatalogStore, MemoryCatalog, TenantRecord, TenantStatus, TenantStore};
    use crate::routes::{SharedCatalog, SharedSessions};
    use axum::extract::State;
    use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
    use forge_auth::{MemorySessionStore, SessionScope, TenantBinding, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::Arc;

    fn actor(id: &str, platform: bool) -> CurrentUser {
        CurrentUser {
            session_id: format!("sid-{id}"),
            user: UserAccount {
                id: id.into(),
                username: id.into(),
                password: "x".into(),
                status: UserStatus::Active,
                permissions: vec!["system.user.access".into()],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: platform,
            },
            identity: Identity::default(),
            tenant: TenantBinding::Global,
            product_id: None,
            effective_permissions: None,
        }
    }

    fn request() -> ImpersonationRequest {
        ImpersonationRequest {
            tenant_id: "t1".into(),
            tenant_product_id: None,
            reason: "support ticket".into(),
            ticket: "T-1".into(),
            read_only: None,
            ttl_secs: None,
        }
    }

    async fn catalog() -> SharedCatalog {
        let catalog = MemoryCatalog::new();
        let now = forge_auth::unix_now();
        catalog
            .save_tenant(TenantRecord {
                id: "t1".into(),
                name: "t1".into(),
                status: TenantStatus::Active,
                description: None,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
        Arc::new(catalog)
    }

    #[tokio::test]
    async fn start_requires_platform_admin_and_swaps_the_session() {
        let catalog = catalog().await;
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let audit: SharedAudit = MemoryAuditLog::shared() as SharedAudit;
        sessions
            .create(
                SessionRecord::build(
                    String::from("sid-root"),
                    String::from("root"),
                    vec!["system.user.access".into()],
                    1,
                    Some(String::from("admin")),
                    forge_auth::unix_now(),
                    None,
                    TenantBinding::Global,
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap();

        let denied = start(
            actor("helper", false),
            State(catalog.clone()),
            State(sessions.clone()),
            State(audit.clone()),
            State(SecureSessionCookie(false)),
            Json(request()),
        )
        .await
        .unwrap_err();
        assert!(format!("{denied:?}").contains("impersonation_platform_admin_only"));

        let response = start(
            actor("root", true),
            State(catalog.clone()),
            State(sessions.clone()),
            State(audit.clone()),
            State(SecureSessionCookie(false)),
            Json(request()),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cookie = response
            .headers()
            .get(http::header::SET_COOKIE)
            .expect("session cookie");
        assert!(cookie.to_str().unwrap().contains("forge_session"));
        // The old session is gone; the new one is read-only impersonation.
        assert!(sessions.get("sid-root").await.unwrap().is_none());
        let created = sessions
            .list_sessions()
            .await
            .unwrap()
            .into_iter()
            .find(|session| {
                session.user_id == "root" && session.impersonation.is_some()
            })
            .expect("impersonation session");
        let grant = created.impersonation.clone().unwrap();
        assert!(grant.read_only);
        assert_eq!(grant.tenant_id, "t1");
        assert_ne!(created.scope, SessionScope::Control);

        // Ending restores the actor session.
        let ended = end(
            CurrentUser {
                session_id: created.session_id.clone(),
                ..actor("root", true)
            },
            State(sessions.clone()),
            State(audit),
            State(SecureSessionCookie(false)),
        )
        .await
        .unwrap();
        assert_eq!(ended.status(), StatusCode::OK);
        // Ending drops the impersonation session and issues a fresh control one.
        assert!(sessions.get(&created.session_id).await.unwrap().is_none());
        let control = sessions
            .list_sessions()
            .await
            .unwrap()
            .into_iter()
            .find(|session| session.user_id == "root" && session.impersonation.is_none())
            .expect("control session");
        assert_eq!(control.scope, SessionScope::Control);
    }

    #[tokio::test]
    async fn end_without_impersonation_is_a_bad_request() {
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        sessions
            .create(
                SessionRecord::build(
                    String::from("sid-plain"),
                    String::from("root"),
                    vec![],
                    1,
                    Some(String::from("admin")),
                    forge_auth::unix_now(),
                    None,
                    TenantBinding::Global,
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        let error = end(
            CurrentUser {
                session_id: "sid-plain".into(),
                ..actor("root", true)
            },
            State(sessions),
            State(MemoryAuditLog::shared() as SharedAudit),
            State(SecureSessionCookie(false)),
        )
        .await
        .unwrap_err();
        assert!(format!("{error:?}").contains("not_impersonating"));
    }
}
