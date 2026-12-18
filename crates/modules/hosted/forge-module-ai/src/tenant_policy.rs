//! Host tenancy policy for the AI Admin control plane.
//!
//! `FORGE_TENANT_MODE` is closed into [`AiHttpState::tenant_scoped`] at assemble
//! time. Handlers must not trust client-supplied `tenant_id` as an isolation
//! boundary:
//!
//! - **single** (`tenant_scoped = false`) — client tenant is cleared; rows use
//!   the reserved `default` tenant / shared platform configuration.
//! - **multi** (`tenant_scoped = true`) — non-platform actors are bound to
//!   `attrs.tenant`; only `*` may write global (`tenant_id = None`) or address
//!   another tenant.

use forge_auth::{has_permission, CurrentUser};
use forge_kernel::core::{attrs_tenant, attrs_tenant_context};
use forge_web_axum::WebError;

/// Whether the actor holds the deployment-wide wildcard.
pub fn is_super_admin(user: &CurrentUser) -> bool {
    has_permission(user, "*")
}

/// Shared configuration (connections, deployments, credentials, prompts,
/// rate-limit policies) is visible to every tenant, so writes require the
/// deployment-wide wildcard in multi mode.
pub fn require_platform_admin(user: &CurrentUser, tenant_scoped: bool) -> Result<(), WebError> {
    if !tenant_scoped || is_super_admin(user) {
        return Ok(());
    }
    Err(WebError::Forbidden("platform_admin_required".into()))
}

fn normalize(raw: Option<String>) -> Result<Option<String>, WebError> {
    match raw {
        None => Ok(None),
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            forge_kernel::core::validate_tenant_id(trimmed)
                .map(Some)
                .map_err(|_| WebError::BadRequest("tenant_invalid".into()))
        }
    }
}

fn session_tenant(user: &CurrentUser) -> Result<String, WebError> {
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    forge_kernel::core::validate_tenant_id(raw)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
}

/// Effective `tenant_id` stamped on a control-plane write.
///
/// - single → always `None` (shared / default path)
/// - multi + `*` → requested value (including `None` for global)
/// - multi + tenant admin → must equal session tenant; `None` (global write)
///   is `platform_admin_required`
pub fn resolve_write_tenant(
    user: &CurrentUser,
    tenant_scoped: bool,
    requested: Option<String>,
) -> Result<Option<String>, WebError> {
    if !tenant_scoped {
        return Ok(None);
    }
    let requested = normalize(requested)?;
    if is_super_admin(user) {
        // AI writes are explicit: `None` means global configuration. The
        // console pre-fills the selected tenant when creating tenant-scoped
        // rows; the context header only scopes reads.
        return Ok(requested);
    }
    let session = session_tenant(user)?;
    match requested {
        None => Err(WebError::Forbidden("platform_admin_required".into())),
        Some(tenant) if tenant == session => Ok(Some(tenant)),
        Some(_) => Err(WebError::Forbidden("tenant_mismatch".into())),
    }
}

/// How list / resolve / invocation queries bind tenant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryTenant {
    /// No tenant filter (single mode, or platform admin with no filter).
    Unscoped,
    /// Exact tenant only (platform admin filter, or forced session).
    Exact(String),
    /// Tenant admin listing: session rows plus global (`tenant_id = None`).
    SessionOrGlobal(String),
}

/// Resolve a client-supplied query/resolve tenant.
///
/// - single → [`QueryTenant::Unscoped`] (client filter ignored)
/// - multi + `*` → optional exact filter, else unscoped
/// - multi + tenant admin → session (or session+global for list); mismatch → 403
pub fn resolve_query_tenant(
    user: &CurrentUser,
    tenant_scoped: bool,
    requested: Option<String>,
    allow_global_with_session: bool,
) -> Result<QueryTenant, WebError> {
    if !tenant_scoped {
        return Ok(QueryTenant::Unscoped);
    }
    let requested = normalize(requested)?;
    if is_super_admin(user) {
        if let Some(tenant) = requested {
            return Ok(QueryTenant::Exact(tenant));
        }
        if let Some(tenant) = attrs_tenant_context(&user.user.attrs) {
            return Ok(if allow_global_with_session {
                QueryTenant::SessionOrGlobal(tenant.to_string())
            } else {
                QueryTenant::Exact(tenant.to_string())
            });
        }
        return Ok(QueryTenant::Unscoped);
    }
    let session = session_tenant(user)?;
    match requested {
        None if allow_global_with_session => Ok(QueryTenant::SessionOrGlobal(session)),
        None => Ok(QueryTenant::Exact(session)),
        Some(tenant) if tenant == session && allow_global_with_session => {
            Ok(QueryTenant::SessionOrGlobal(session))
        }
        Some(tenant) if tenant == session => Ok(QueryTenant::Exact(session)),
        Some(_) => Err(WebError::Forbidden("tenant_mismatch".into())),
    }
}

/// Whether a stored `tenant_id` is visible under [`QueryTenant`].
pub fn record_visible(query: &QueryTenant, record_tenant: Option<&str>) -> bool {
    match query {
        QueryTenant::Unscoped => true,
        QueryTenant::Exact(tenant) => record_tenant == Some(tenant.as_str()),
        QueryTenant::SessionOrGlobal(tenant) => match record_tenant {
            // No cross-scope fallback: tenant reads never include deployment
            // (tenant_id = None) rows.
            None => false,
            Some(value) => value == tenant.as_str(),
        },
    }
}

/// Effective tenant id passed into route resolution.
pub fn resolve_context_tenant(
    user: &CurrentUser,
    tenant_scoped: bool,
    requested: Option<String>,
) -> Result<Option<String>, WebError> {
    match resolve_query_tenant(user, tenant_scoped, requested, false)? {
        QueryTenant::Unscoped => Ok(None),
        QueryTenant::Exact(tenant) | QueryTenant::SessionOrGlobal(tenant) => Ok(Some(tenant)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_auth::{UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity, TENANT_ATTR};

    fn user(permissions: &[&str], tenant: Option<&str>) -> CurrentUser {
        let mut attrs = AttrMap::new();
        if let Some(tenant) = tenant {
            attrs.insert(TENANT_ATTR, tenant);
        }
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: "x".into(),
                status: UserStatus::Active,
                permissions: permissions.iter().map(|p| (*p).to_string()).collect(),
                perm_version: 1,
                deleted: false,
                attrs: attrs.clone(),
                allowed_entries: vec![],
                locale: "zh-CN".into(),
            
                is_super_admin: false,},
            identity: Identity {
                user_id: Some("u1".into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
        
            tenant: forge_auth::TenantBinding::single_default(),
        product_id: None,
            effective_permissions: None,
        }
    }

    #[test]
    fn single_mode_clears_write_and_query() {
        let actor = user(&["ai.route.write"], Some("t1"));
        assert_eq!(
            resolve_write_tenant(&actor, false, Some("t1".into())).unwrap(),
            None
        );
        assert_eq!(
            resolve_query_tenant(&actor, false, Some("t1".into()), true).unwrap(),
            QueryTenant::Unscoped
        );
    }

    #[test]
    fn multi_tenant_admin_cannot_write_global_or_foreign() {
        let actor = user(&["ai.route.write"], Some("t1"));
        assert!(matches!(
            resolve_write_tenant(&actor, true, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "platform_admin_required"
        ));
        assert!(matches!(
            resolve_write_tenant(&actor, true, Some("t2".into())).unwrap_err(),
            WebError::Forbidden(msg) if msg == "tenant_mismatch"
        ));
        assert_eq!(
            resolve_write_tenant(&actor, true, Some("t1".into())).unwrap(),
            Some("t1".into())
        );
    }

    #[test]
    fn multi_platform_admin_may_write_global_or_any() {
        let actor = user(&["*"], Some("default"));
        assert_eq!(resolve_write_tenant(&actor, true, None).unwrap(), None);
        assert_eq!(
            resolve_write_tenant(&actor, true, Some("t2".into())).unwrap(),
            Some("t2".into())
        );
    }

    #[test]
    fn platform_admin_tenant_context_scopes_queries_and_writes() {
        let mut actor = user(&["*"], Some("default"));
        actor
            .user
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "tenant-b");
        actor
            .identity
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "tenant-b");
        assert_eq!(resolve_write_tenant(&actor, true, None).unwrap(), None);
        assert_eq!(
            resolve_write_tenant(&actor, true, Some("tenant-b".into())).unwrap(),
            Some("tenant-b".into())
        );
        assert_eq!(
            resolve_query_tenant(&actor, true, None, true).unwrap(),
            QueryTenant::SessionOrGlobal("tenant-b".into())
        );
        assert_eq!(
            resolve_query_tenant(&actor, true, None, false).unwrap(),
            QueryTenant::Exact("tenant-b".into())
        );
        assert_eq!(
            resolve_query_tenant(&actor, true, Some("t9".into()), true).unwrap(),
            QueryTenant::Exact("t9".into())
        );
    }

    #[test]
    fn multi_missing_tenant_attr_fails_closed() {
        let actor = user(&["ai.route.write"], None);
        assert!(matches!(
            resolve_write_tenant(&actor, true, Some("t1".into())).unwrap_err(),
            WebError::Forbidden(msg) if msg == "tenant_required"
        ));
    }

    #[test]
    fn list_visibility_never_includes_deployment_for_tenant_admin() {
        let q = QueryTenant::SessionOrGlobal("t1".into());
        assert!(!record_visible(&q, None));
        assert!(record_visible(&q, Some("t1")));
        assert!(!record_visible(&q, Some("t2")));
    }
}
