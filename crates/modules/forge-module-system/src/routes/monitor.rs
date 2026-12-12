//! Monitoring routes: login logs, sessions, dashboard, server telemetry, access checks.

use super::{
    require_perm, SharedAdminRuntime, SharedCatalog, SharedSessions, SharedUsers, LIST_PAGE,
};
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::AdminPrincipal;
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_web_axum::WebError;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Host CPU/memory/disk/process snapshot (server monitoring page).
pub(super) async fn system_monitor(user: CurrentUser) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.monitor.access")?;
    serde_json::to_value(crate::sys_monitor::snapshot())
        .map(Json)
        .map_err(|e| WebError::Internal(e.to_string()))
}

pub(super) async fn list_login_logs(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.login_log.access")?;
    let page = crate::paging::parse(&params, LIST_PAGE)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let (logs, total) = catalog
        .login_logs_page(page.q.clone(), page.start, page.limit)
        .await
        .map_err(WebError::Internal)?;
    let data: Vec<Value> = crate::paging::serialize_all(logs);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn list_sessions(
    user: CurrentUser,
    State(sessions): State<SharedSessions>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.session.access")?;
    let data = sessions.list_sessions().await.map_err(WebError::from)?;
    let rows: Vec<_> = data
        .into_iter()
        .map(|s| {
            json!({
                "id": s.session_id,
                "user_id": s.user_id,
                "entry_id": s.entry_id,
                "perm_version": s.perm_version,
                "created_at_unix": s.created_at_unix,
                "expires_at_unix": s.expires_at_unix,
            })
        })
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

pub(super) async fn kick_session(
    user: CurrentUser,
    Path(id): Path<String>,
    State(sessions): State<SharedSessions>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.session.kick")?;
    sessions.delete(&id).await.map_err(WebError::from)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn dashboard(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(sessions): State<SharedSessions>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.monitor.access")?;
    let uc = users.list().await.map_err(WebError::from)?.len();
    let sc = sessions
        .list_sessions()
        .await
        .map_err(WebError::from)?
        .len();
    let stats = catalog
        .dashboard_stats(uc, sc)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": stats })))
}

pub(super) async fn access_check_handler(
    user: CurrentUser,
    Query(q): Query<BTreeMap<String, String>>,
    State(admin): State<SharedAdminRuntime>,
) -> Result<Json<Value>, WebError> {
    // Permission-code checks (system pages) and resource/action checks.
    if let Some(code) = q.get("permission") {
        let ok = permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
            || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*");
        return Ok(Json(json!({ "can": ok, "allowed": ok })));
    }
    let resource = q
        .get("resource")
        .cloned()
        .ok_or_else(|| WebError::BadRequest("resource or permission required".into()))?;
    let action = q.get("action").cloned().unwrap_or_else(|| "list".into());
    let principal =
        AdminPrincipal::from_identity(user.identity.clone(), user.user.permissions.clone());
    let can = admin
        .can(&principal, &resource, &action)
        .map_err(WebError::from)?;
    Ok(Json(json!({ "can": can })))
}
