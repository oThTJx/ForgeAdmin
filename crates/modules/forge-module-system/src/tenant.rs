//! Tenant isolation seam.
//!
//! Tenant mode is host configuration (`FORGE_TENANT_MODE`), not a per-request
//! choice: the host closes a [`TenantScope`] into [`SystemState`] once and every
//! handler consults it. Two rules follow from that:
//!
//! - **Off** (`required == false`): tenants are invisible; nothing is filtered
//!   or stamped. Role/menu writes are ordinary operator writes.
//! - **Required** (`required == true`): the actor must carry a `tenant` attr,
//!   only same-tenant rows are addressable, and cross-tenant writes to shared
//!   configuration (roles, menus) are reserved to platform administrators
//!   (`*`), because such rows are visible to every tenant.
//!
//! The **last super administrator** guard is deliberately *not* per tenant: it
//! is computed deployment-wide (ruling R12, see
//! [`crate::authz_guard::would_remove_last_super_admin`]). A tenant may lose its
//! only super administrator while another tenant still has one; the deployment
//! as a whole never loses its last one.
//!
//! [`SystemState`]: crate::routes::SystemState

use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_web_axum::WebError;
use std::sync::Arc;

/// Tenant mode as seen by handlers.
#[derive(Debug, Clone, Copy)]
pub struct TenantScope {
    pub required: bool,
}

pub type SharedTenantScope = Arc<TenantScope>;

/// The actor's tenant in required mode; `None` in off mode.
///
/// A missing `tenant` attr fails closed with `403 tenant_required`: an
/// un-stamped actor cannot be isolated, so it must not act.
pub fn actor_tenant(user: &CurrentUser, scope: &TenantScope) -> Result<Option<String>, WebError> {
    if !scope.required {
        return Ok(None);
    }
    user.user
        .attrs
        .get("tenant")
        .map(|t| Some(t.to_string()))
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))
}

/// Whether `target` is addressable by `actor`. Off mode sees everything; in
/// required mode a missing tenant on either side is invisible (fail-closed).
pub fn tenant_visible(scope: &TenantScope, actor: Option<&str>, target: Option<&str>) -> bool {
    if !scope.required {
        return true;
    }
    match (actor, target) {
        (Some(a), Some(t)) => a == t,
        _ => false,
    }
}

/// Guard shared configuration writes (roles, menus).
///
/// In required mode only platform administrators hold the cross-tenant
/// wildcard; every other actor is confined to tenant-scoped resources.
pub fn require_platform_admin(user: &CurrentUser, scope: &TenantScope) -> Result<(), WebError> {
    if !scope.required {
        return Ok(());
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        Ok(())
    } else {
        Err(WebError::Forbidden("platform_admin_required".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_auth::{UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};

    fn actor(permissions: &[&str], tenant: Option<&str>) -> CurrentUser {
        let mut attrs = AttrMap::new();
        if let Some(tenant) = tenant {
            attrs.insert("tenant", tenant);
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
            },
            identity: Identity {
                user_id: Some("u1".into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
        }
    }

    const OFF: TenantScope = TenantScope { required: false };
    const ON: TenantScope = TenantScope { required: true };

    #[test]
    fn off_mode_allows_everything() {
        assert!(tenant_visible(&OFF, None, Some("a")));
        assert!(tenant_visible(&OFF, None, None));
        assert_eq!(actor_tenant(&actor(&[], None), &OFF).unwrap(), None);
        assert!(require_platform_admin(&actor(&[], None), &OFF).is_ok());
    }

    #[test]
    fn required_mode_isolates_tenants() {
        assert!(tenant_visible(&ON, Some("a"), Some("a")));
        assert!(!tenant_visible(&ON, Some("a"), Some("b")));
        assert!(!tenant_visible(&ON, Some("a"), None));
        assert!(!tenant_visible(&ON, None, Some("a")));
    }

    #[test]
    fn required_mode_requires_an_actor_tenant() {
        assert_eq!(
            actor_tenant(&actor(&["*"], Some("default")), &ON).unwrap(),
            Some("default".into())
        );
        assert_eq!(
            format!("{:?}", actor_tenant(&actor(&["*"], None), &ON).unwrap_err()),
            format!("{:?}", WebError::Forbidden("tenant_required".into()))
        );
    }

    #[test]
    fn required_mode_reserves_shared_writes_to_platform_admins() {
        assert!(require_platform_admin(&actor(&["*"], Some("default")), &ON).is_ok());
        assert_eq!(
            format!(
                "{:?}",
                require_platform_admin(&actor(&["system.role.update"], Some("default")), &ON)
                    .unwrap_err()
            ),
            format!(
                "{:?}",
                WebError::Forbidden("platform_admin_required".into())
            )
        );
    }
}
