//! Tenant isolation seam.
//!
//! Tenant mode is host configuration (`FORGE_TENANT_MODE`), not a per-request
//! choice: the host closes a [`TenantScope`] into [`SystemState`] once and every
//! handler consults it.
//!
//! Platform administrators (`*`) get two modes:
//!
//! - no `tenant_context` attr → **all tenants** (reads are unscoped; writes
//!   require an explicit target or the actor's own tenant);
//! - `tenant_context` attr → the selected tenant (set from the Admin console
//!   switcher header by the auth middleware).
//!
//! Non-platform actors are always confined to their own `tenant` attr.
//!
//! The **last super administrator** guard is deliberately *not* per tenant: it
//! is computed deployment-wide (ruling R12, see
//! [`crate::authz_guard::would_remove_last_super_admin`]). A tenant may lose its
//! only super administrator while another tenant still has one; the deployment
//! as a whole never loses its last one.
//!
//! [`SystemState`]: crate::routes::SystemState

use forge_auth::CurrentUser;
use forge_kernel::core::{
    attrs_tenant, attrs_tenant_context, permissions_grant, validate_tenant_id,
};
use forge_web_axum::WebError;
use std::sync::Arc;

/// Tenant mode as seen by handlers.
#[derive(Debug, Clone, Copy)]
pub struct TenantScope {
    pub required: bool,
}

pub type SharedTenantScope = Arc<TenantScope>;

/// Effective tenant view for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TenantAccess {
    All,
    Tenant(String),
}

impl TenantAccess {
    pub fn as_tenant(&self) -> Option<&str> {
        match self {
            Self::All => None,
            Self::Tenant(tenant) => Some(tenant),
        }
    }

    pub fn matches(&self, target: Option<&str>) -> bool {
        match self {
            Self::All => true,
            Self::Tenant(tenant) => target == Some(tenant.as_str()),
        }
    }

    /// Tenant column filter for list queries (`None` = no filter).
    pub fn filter(&self) -> Option<&str> {
        self.as_tenant()
    }
}

/// Effective access. `None` means tenant mode is off (no tenant management).
pub fn actor_access(
    user: &CurrentUser,
    scope: &TenantScope,
) -> Result<Option<TenantAccess>, WebError> {
    if !scope.required {
        return Ok(None);
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        return Ok(Some(match attrs_tenant_context(&user.user.attrs) {
            Some(tenant) => TenantAccess::Tenant(tenant.to_string()),
            None => TenantAccess::All,
        }));
    }
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    let tenant =
        validate_tenant_id(raw).map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
    Ok(Some(TenantAccess::Tenant(tenant)))
}

/// Whether `target` is addressable. Off mode / `All` see everything; a missing
/// target tenant stays invisible to a tenant-scoped actor (fail closed).
pub fn access_visible(access: Option<&TenantAccess>, target: Option<&str>) -> bool {
    match access {
        None | Some(TenantAccess::All) => true,
        Some(access) => access.matches(target),
    }
}

/// Tenant column filter for list queries.
pub fn access_filter(access: Option<&TenantAccess>) -> Option<&str> {
    access.and_then(TenantAccess::filter)
}

/// Resolve the tenant stamped on a write.
///
/// - off → `None` (nothing is stamped)
/// - platform admin → requested tenant, else the selected context, else the
///   actor's own tenant; a missing target is `tenant_required`
/// - tenant actor → own tenant only; a different requested value is
///   `tenant_mismatch`
pub fn resolve_write_tenant(
    user: &CurrentUser,
    scope: &TenantScope,
    requested: Option<&str>,
) -> Result<Option<String>, WebError> {
    if !scope.required {
        return Ok(None);
    }
    let requested = requested
        .map(|value| {
            validate_tenant_id(value).map_err(|_| WebError::BadRequest("tenant_invalid".into()))
        })
        .transpose()?;
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        let selected = requested
            .or_else(|| attrs_tenant_context(&user.user.attrs).map(str::to_string))
            .or_else(|| attrs_tenant(&user.user.attrs).map(str::to_string));
        return selected
            .map(Some)
            .ok_or_else(|| WebError::Forbidden("tenant_required".into()));
    }
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    let own = validate_tenant_id(raw).map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
    match requested {
        None => Ok(Some(own)),
        Some(tenant) if tenant == own => Ok(Some(own)),
        Some(_) => Err(WebError::Forbidden("tenant_mismatch".into())),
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

/// One-time repair: the default tenant was auto-registered with its id as the
/// display name before human naming existed. Rename only that untouched row.
pub async fn repair_default_tenant_name(
    catalog: &dyn crate::catalog::CatalogStore,
) -> Result<bool, String> {
    const SINGLE_TENANT: &str = forge_kernel::core::SINGLE_TENANT_ID;
    let Some(mut tenant) = catalog.get_tenant(SINGLE_TENANT.into()).await? else {
        return Ok(false);
    };
    if tenant.name != tenant.id {
        return Ok(false);
    }
    tenant.name = "Default".into();
    tenant.updated_at = forge_auth::unix_now();
    catalog.save_tenant(tenant).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_auth::{UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity, TENANT_ATTR};

    fn actor(permissions: &[&str], tenant: Option<&str>) -> CurrentUser {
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
        let access = actor_access(&actor(&[], None), &OFF).unwrap();
        assert!(access.is_none());
        assert!(access_visible(access.as_ref(), Some("a")));
        assert!(access_visible(access.as_ref(), None));
        assert_eq!(
            resolve_write_tenant(&actor(&[], None), &OFF, Some("a")).unwrap(),
            None
        );
        assert!(require_platform_admin(&actor(&[], None), &OFF).is_ok());
    }

    #[test]
    fn required_mode_scopes_tenant_actors() {
        let actor = actor(&["system.user.access"], Some("a"));
        let access = actor_access(&actor, &ON).unwrap();
        assert_eq!(access, Some(TenantAccess::Tenant("a".into())));
        assert!(access_visible(access.as_ref(), Some("a")));
        assert!(!access_visible(access.as_ref(), Some("b")));
        assert!(!access_visible(access.as_ref(), None));
        assert_eq!(access_filter(access.as_ref()), Some("a"));
        assert_eq!(
            resolve_write_tenant(&actor, &ON, None).unwrap(),
            Some("a".into())
        );
        assert!(matches!(
            resolve_write_tenant(&actor, &ON, Some("b")).unwrap_err(),
            WebError::Forbidden(msg) if msg == "tenant_mismatch"
        ));
    }

    #[test]
    fn platform_admin_sees_all_until_a_context_is_selected() {
        let admin = actor(&["*"], Some("default"));
        let access = actor_access(&admin, &ON).unwrap();
        assert_eq!(access, Some(TenantAccess::All));
        assert!(access_visible(access.as_ref(), Some("b")));

        let mut with_context = actor(&["*"], Some("default"));
        with_context
            .user
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "tenant-b");
        with_context
            .identity
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "tenant-b");
        let access = actor_access(&with_context, &ON).unwrap();
        assert_eq!(access, Some(TenantAccess::Tenant("tenant-b".into())));
        assert_eq!(
            resolve_write_tenant(&with_context, &ON, None).unwrap(),
            Some("tenant-b".into())
        );
    }

    #[test]
    fn required_mode_reserves_shared_writes_to_platform_admins() {
        assert!(require_platform_admin(&actor(&["*"], Some("default")), &ON).is_ok());
        assert!(matches!(
            require_platform_admin(&actor(&["system.role.update"], Some("default")), &ON)
                .unwrap_err(),
            WebError::Forbidden(msg) if msg == "platform_admin_required"
        ));
    }
}

#[cfg(test)]
mod repair_tests {
    use crate::catalog::*;
    use crate::tenant::repair_default_tenant_name;
    use std::sync::Arc;

    #[tokio::test]
    async fn repairs_placeholder_default_tenant_name_once() {
        let catalog = Arc::new(MemoryCatalog::new());
        catalog
            .save_tenant(TenantRecord {
                id: "default".into(),
                name: "default".into(),
                status: TenantStatus::Active,
                description: None,
                created_at: 0,
                updated_at: 0,
            })
            .await
            .expect("seed placeholder tenant");

        assert!(repair_default_tenant_name(catalog.as_ref())
            .await
            .expect("repair"));
        let tenant = catalog
            .get_tenant("default".into())
            .await
            .expect("get")
            .expect("row");
        assert_eq!(tenant.name, "Default");
        assert!(!repair_default_tenant_name(catalog.as_ref())
            .await
            .expect("second repair"));
    }
}
