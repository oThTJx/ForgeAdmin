//! Monitoring routes: login logs, sessions, dashboard, server telemetry, access checks.

use super::{
    require_perm, SharedAdminRuntime, SharedCatalog, SharedSessions, SharedUsers, LIST_PAGE,
};
use crate::tenant::{access_filter, access_visible, actor_access, SharedTenantScope};
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{AdminPrincipal, SharedAudit};
use forge_auth::{CurrentUser, SessionRecord, UserAccount};
use forge_kernel::core::permissions_grant;
use forge_web_axum::WebError;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

/// Host CPU/memory/disk/process snapshot (server monitoring page).
pub(super) async fn system_monitor(user: CurrentUser) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.monitor.access")?;
    serde_json::to_value(crate::sys_monitor::snapshot())
        .map(Json)
        .map_err(|e| WebError::Internal(e.to_string()))
}

/// User ids belonging to `tenant` (required mode filter set).
async fn tenant_user_ids(
    users: &SharedUsers,
    tenant: Option<&str>,
) -> Result<Option<Vec<String>>, WebError> {
    let Some(tenant) = tenant else {
        return Ok(None);
    };
    let ids = users
        .list()
        .await
        .map_err(WebError::from)?
        .into_iter()
        .filter(|account| account.attrs.get("tenant") == Some(tenant))
        .map(|account| account.id)
        .collect();
    Ok(Some(ids))
}

fn session_json(s: SessionRecord) -> Value {
    json!({
        "id": s.session_id,
        "user_id": s.user_id,
        "entry_id": s.entry_id,
        "perm_version": s.perm_version,
        "created_at_unix": s.created_at_unix,
        "expires_at_unix": s.expires_at_unix,
    })
}

pub(super) async fn list_login_logs(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.login_log.access")?;
    let access = actor_access(&user, &scope)?;
    let page = crate::paging::parse(&params, LIST_PAGE)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let tenant_filter = crate::tenant::tenant_filter(&user, &params)?;
    if let Some(tenant) = tenant_filter.as_deref() {
        forge_admin_runtime::append_audit(
            &*audit,
            Some(&user.user.id),
            "system.login_logs",
            Some(tenant),
            "read",
            None,
            Some(json!({ "tenant_id": tenant })),
        )
        .await?;
    }
    let scope_filter = tenant_filter
        .as_deref()
        .or_else(|| access_filter(access.as_ref()));
    let allowed = tenant_user_ids(&users, scope_filter).await?;
    let (logs, total) = catalog
        .login_logs_page(page.q.clone(), page.start, page.limit, allowed)
        .await
        .map_err(WebError::Internal)?;
    let data: Vec<Value> = crate::paging::serialize_all(logs);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn list_sessions(
    user: CurrentUser,
    State(sessions): State<SharedSessions>,
    State(users): State<SharedUsers>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.session.access")?;
    let access = actor_access(&user, &scope)?;
    let tenant_filter = crate::tenant::tenant_filter(&user, &params)?;
    if let Some(tenant) = tenant_filter.as_deref() {
        // Cross-tenant reads are audited: the platform domain may narrow any
        // tenant, but the access stays attributable.
        forge_admin_runtime::append_audit(
            &*audit,
            Some(&user.user.id),
            "system.sessions",
            Some(tenant),
            "read",
            None,
            Some(json!({ "tenant_id": tenant })),
        )
        .await?;
    }
    let data = sessions.list_sessions().await.map_err(WebError::from)?;
    let allowed_users: Option<HashSet<String>> = match access_filter(access.as_ref()) {
        None => None,
        Some(tenant) => Some(
            users
                .list()
                .await
                .map_err(WebError::from)?
                .into_iter()
                .filter(|account| account.attrs.get("tenant") == Some(tenant))
                .map(|account| account.id)
                .collect(),
        ),
    };
    let rows: Vec<_> = data
        .into_iter()
        .filter(|s| {
            tenant_filter.as_deref().is_none_or(|tenant| {
                matches!(&s.tenant, forge_auth::TenantBinding::Tenant { tenant_id } if tenant_id == tenant)
            })
        })
        .filter(|s| {
            allowed_users
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&s.user_id))
        })
        .map(session_json)
        .collect();
    let total = rows.len();
    Ok(Json(json!({ "data": rows, "total": total })))
}

pub(super) async fn kick_session(
    user: CurrentUser,
    Path(id): Path<String>,
    State(sessions): State<SharedSessions>,
    State(users): State<SharedUsers>,
    State(scope): State<SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.session.kick")?;
    let access = actor_access(&user, &scope)?;
    if let Some(access) = access
        .as_ref()
        .filter(|access| access.as_tenant().is_some())
    {
        let list = sessions.list_sessions().await.map_err(WebError::from)?;
        let Some(target) = list.into_iter().find(|s| s.session_id == id) else {
            return Err(WebError::NotFound);
        };
        let account: Option<UserAccount> = users
            .find_by_id(&target.user_id)
            .await
            .map_err(WebError::from)?;
        let target_tenant = account.as_ref().and_then(|a| a.attrs.get("tenant"));
        if !access_visible(Some(access), target_tenant) {
            return Err(WebError::NotFound);
        }
    }
    sessions.delete(&id).await.map_err(WebError::from)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn dashboard(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(sessions): State<SharedSessions>,
    State(scope): State<SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.monitor.access")?;
    let access = actor_access(&user, &scope)?;
    let accounts = users.list().await.map_err(WebError::from)?;
    let (uc, allowed) = match access_filter(access.as_ref()) {
        None => (accounts.len(), None),
        Some(tenant) => {
            let scoped: Vec<_> = accounts
                .into_iter()
                .filter(|account| account.attrs.get("tenant") == Some(tenant))
                .collect();
            let ids: Vec<String> = scoped.iter().map(|a| a.id.clone()).collect();
            (scoped.len(), Some(ids))
        }
    };
    let all_sessions = sessions.list_sessions().await.map_err(WebError::from)?;
    let sc = match allowed.as_ref() {
        None => all_sessions.len(),
        Some(ids) => {
            let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
            all_sessions
                .into_iter()
                .filter(|s| set.contains(s.user_id.as_str()))
                .count()
        }
    };
    let stats = catalog
        .dashboard_stats(uc, sc, allowed)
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

#[cfg(test)]
mod monitor_tenant_tests {
    use super::SharedSessions;
    use super::*;
use forge_admin_runtime::SharedAudit;
    use crate::catalog::{LoginLogRecord, MemoryCatalog};
    use crate::routes::SharedCatalog;
    use axum::extract::{Path, Query, State};
    use forge_auth::{
        MemorySessionStore, MemoryUserDirectory, SessionRecord, SessionStore, UserAccount,
        UserDirectory, UserStatus,
    };
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::Arc;

    fn account(id: &str, tenant: Option<&str>) -> UserAccount {
        let mut attrs = AttrMap::new();
        if let Some(tenant) = tenant {
            attrs.insert("tenant", tenant);
        }
        UserAccount {
            id: id.into(),
            username: id.into(),
            password: String::new(),
            status: UserStatus::Active,
            permissions: vec!["system.session.access".into(), "system.session.kick".into()],
            perm_version: 1,
            deleted: false,
            attrs: attrs.clone(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: false,
        }
    }

    fn actor(id: &str, tenant: Option<&str>, perms: &[&str]) -> CurrentUser {
        let mut attrs = AttrMap::new();
        if let Some(tenant) = tenant {
            attrs.insert("tenant", tenant);
        }
        CurrentUser {
            session_id: format!("sess-{id}"),
            user: UserAccount {
                id: id.into(),
                username: id.into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: perms.iter().map(|p| (*p).to_string()).collect(),
                perm_version: 1,
                deleted: false,
                attrs: attrs.clone(),
                allowed_entries: vec![],
                locale: "zh-CN".into(),
                is_super_admin: false,
            },
            identity: Identity {
                user_id: Some(id.into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
            tenant: forge_auth::TenantBinding::single_default(),
            app_key: None,
        product_id: None,
        }
    }

    fn on() -> SharedTenantScope {
        Arc::new(crate::tenant::TenantScope::Multi)
    }

    async fn seed_users(dir: &dyn UserDirectory) {
        dir.save(account("a1", Some("a"))).await.unwrap();
        dir.save(account("b1", Some("b"))).await.unwrap();
    }

    async fn put_session(store: &dyn SessionStore, session: SessionRecord) {
        store.create(session).await.unwrap();
    }

    #[tokio::test]
    async fn multi_mode_lists_only_same_tenant_sessions() {
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        seed_users(users.as_ref()).await;
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        put_session(
            sessions.as_ref(),
            SessionRecord {
                session_id: "sa".into(),
                user_id: "a1".into(),
                permissions: vec![],
                perm_version: 1,
                entry_id: None,
                created_at_unix: 1,
                expires_at_unix: None,
                tenant: forge_auth::TenantBinding::single_default(),
                app_key: None,
            product_id: None,
            },
        )
        .await;
        put_session(
            sessions.as_ref(),
            SessionRecord {
                session_id: "sb".into(),
                user_id: "b1".into(),
                permissions: vec![],
                perm_version: 1,
                entry_id: None,
                created_at_unix: 2,
                expires_at_unix: None,
                tenant: forge_auth::TenantBinding::single_default(),
                app_key: None,
            product_id: None,
            },
        )
        .await;

        let out = list_sessions(
            actor("a1", Some("a"), &["system.session.access"]),
            State(sessions.clone()),
            State(users.clone()),
            State(on()),
            State(audit()),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(1));
        assert_eq!(out.0["data"][0]["id"], "sa");
    }

    #[tokio::test]
    async fn multi_mode_kick_cross_tenant_is_not_found() {
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        seed_users(users.as_ref()).await;
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        put_session(
            sessions.as_ref(),
            SessionRecord {
                session_id: "sb".into(),
                user_id: "b1".into(),
                permissions: vec![],
                perm_version: 1,
                entry_id: None,
                created_at_unix: 2,
                expires_at_unix: None,
                tenant: forge_auth::TenantBinding::single_default(),
                app_key: None,
            product_id: None,
            },
        )
        .await;

        let err = kick_session(
            actor("a1", Some("a"), &["system.session.kick"]),
            Path("sb".into()),
            State(sessions.clone()),
            State(users.clone()),
            State(on()),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, WebError::NotFound));
        assert_eq!(sessions.list_sessions().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn multi_mode_login_logs_hide_foreign_and_anonymous() {
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        seed_users(users.as_ref()).await;
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .append_login_log(LoginLogRecord {
                id: "1".into(),
                username: "a1".into(),
                user_id: Some("a1".into()),
                success: true,
                message: "ok".into(),
                at_unix: 10,
                entry: None,
            })
            .await
            .unwrap();
        catalog
            .append_login_log(LoginLogRecord {
                id: "2".into(),
                username: "b1".into(),
                user_id: Some("b1".into()),
                success: true,
                message: "ok".into(),
                at_unix: 11,
                entry: None,
            })
            .await
            .unwrap();
        catalog
            .append_login_log(LoginLogRecord {
                id: "3".into(),
                username: "unknown".into(),
                user_id: None,
                success: false,
                message: "bad password".into(),
                at_unix: 12,
                entry: None,
            })
            .await
            .unwrap();

        let out = list_login_logs(
            actor("a1", Some("a"), &["system.login_log.access"]),
            State(catalog.clone()),
            State(users.clone()),
            State(on()),
            State(audit()),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(1));
        assert_eq!(out.0["data"][0]["id"], "1");

        // Deployment-wide read: the platform flag is the only `All` path
        // (ADR-031 §5), a permission string never widens the tenant filter.
        let mut open_actor = actor("a1", None, &["system.login_log.access"]);
        open_actor.user.is_super_admin = true;
        let open = list_login_logs(
            open_actor,
            State(catalog),
            State(users),
            State(on()),
            State(audit()),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        assert_eq!(open.0["total"], json!(3));
    }

    #[tokio::test]
    async fn multi_mode_dashboard_counts_only_tenant_users() {
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        seed_users(users.as_ref()).await;
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        put_session(
            sessions.as_ref(),
            SessionRecord {
                session_id: "sa".into(),
                user_id: "a1".into(),
                permissions: vec![],
                perm_version: 1,
                entry_id: None,
                created_at_unix: 1,
                expires_at_unix: None,
                tenant: forge_auth::TenantBinding::single_default(),
                app_key: None,
            product_id: None,
            },
        )
        .await;
        put_session(
            sessions.as_ref(),
            SessionRecord {
                session_id: "sb".into(),
                user_id: "b1".into(),
                permissions: vec![],
                perm_version: 1,
                entry_id: None,
                created_at_unix: 2,
                expires_at_unix: None,
                tenant: forge_auth::TenantBinding::single_default(),
                app_key: None,
            product_id: None,
            },
        )
        .await;

        let out = dashboard(
            actor("a1", Some("a"), &["system.monitor.access"]),
            State(catalog),
            State(users),
            State(sessions),
            State(on()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["users"], json!(1));
        assert_eq!(out.0["data"]["sessions"], json!(1));
    }
    fn audit() -> SharedAudit {
        forge_admin_runtime::MemoryAuditLog::shared() as SharedAudit
    }

    #[tokio::test]
    async fn platform_tenant_filter_read_is_audited() {
        let sessions = Arc::new(MemorySessionStore::new());
        let users = Arc::new(MemoryUserDirectory::new());
        users.upsert(account("u1", None)).await.unwrap();
        sessions
            .create(SessionRecord {
                session_id: "s1".into(),
                user_id: "u1".into(),
                permissions: vec![],
                perm_version: 1,
                entry_id: None,
                created_at_unix: 1,
                expires_at_unix: None,
                tenant: forge_auth::TenantBinding::tenant("t1"),
                app_key: None,
                product_id: None,
            })
            .await
            .unwrap();
        let mut admin = actor("root", None, &["system.session.access"]);
        admin.tenant = forge_auth::TenantBinding::Global;
        let log = forge_admin_runtime::MemoryAuditLog::shared();
        let mut params = BTreeMap::new();
        params.insert("tenant_id".to_string(), "t1".to_string());
        let out = list_sessions(
            admin,
            State(sessions.clone()),
            State(users.clone()),
            State(Arc::new(crate::tenant::TenantScope::Multi) as SharedTenantScope),
            State(log.clone() as SharedAudit),
            Query(params),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], 1);
        let entries = log.entries();
        assert!(entries.iter().any(|entry| {
            entry.resource_id == "system.sessions"
                && entry.action == "read"
                && entry.record_id.as_deref() == Some("t1")
        }));
    }

}
