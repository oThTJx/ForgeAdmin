//! Tenant isolation seam.
//!
//! Tenant mode is host configuration (`FORGE_TENANT_MODE`), not a per-request
//! choice: the host closes a [`TenantScope`] into [`SystemState`] once and every
//! handler consults it.
//!
//! - **single**: effective tenant is always the reserved `default` id for
//!   everyone (stamp/filter; no picker).
//! - **multi**: resolve from trusted request context; missing →
//!   `tenant_required`. Platform operators with `TENANT_CONTEXT_ATTR` are
//!   scoped to that tenant; without context they may still see `All` for
//!   registry/list until session `Global` binding lands (MT1 Task 3).
//!
//! Both modes are tenant-enforcing — there is no "off".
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
    attrs_tenant, attrs_tenant_context, validate_tenant_id, SINGLE_TENANT_ID,
};
use forge_web_axum::WebError;
use std::sync::Arc;

/// Host tenant mode as seen by handlers (`FORGE_TENANT_MODE=single|multi`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantScope {
    Single,
    Multi,
}

impl TenantScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Multi => "multi",
        }
    }

    pub fn is_multi(self) -> bool {
        matches!(self, Self::Multi)
    }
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

/// Platform-operator authority (ADR-031 §5).
///
/// The flag is the **only** platform wildcard path: no role row grants `*`, so
/// a tenant role stays confined to the menu nodes it lists and can never widen
/// into deployment-wide authority. `forge_users.permissions` is derived state,
/// not an authority source.
pub fn is_super_admin(user: &forge_auth::UserAccount) -> bool {
    user.is_super_admin
}

pub fn is_super_admin_actor(user: &CurrentUser) -> bool {
    is_super_admin(&user.user)
}

/// Platform-domain principal: the session is bound globally (no tenant).
pub fn is_platform_domain_actor(user: &CurrentUser) -> bool {
    matches!(user.tenant, forge_auth::TenantBinding::Global)
}

/// Deployment console gate. A tenant-domain actor never manages the deployment
/// itself, even if a permission code leaked into its role; the super admin
/// passes through the normal permission wildcard, not through this check.
pub fn require_platform_domain(user: &CurrentUser) -> Result<(), WebError> {
    if is_platform_domain_actor(user) {
        Ok(())
    } else {
        Err(WebError::Forbidden("platform_domain_required".into()))
    }
}

/// Parse the optional `tenant_id` list filter.
///
/// Platform-domain actors may narrow any tenant (the audit layer records it);
/// tenant-domain actors must not pass the parameter at all — their own tenant is
/// always the predicate.
pub fn tenant_filter(
    user: &CurrentUser,
    params: &std::collections::BTreeMap<String, String>,
) -> Result<Option<String>, WebError> {
    let Some(raw) = params
        .get("tenant_id")
        .map(String::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    if !is_platform_domain_actor(user) {
        return Err(WebError::Forbidden("tenant_filter_not_allowed".into()));
    }
    let tenant =
        validate_tenant_id(raw).map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    Ok(Some(tenant))
}

/// Effective access for the actor under the host tenant mode.
pub fn actor_access(
    user: &CurrentUser,
    scope: &TenantScope,
) -> Result<Option<TenantAccess>, WebError> {
    // Control shell (Global binding): deployment directory. A selected
    // `TENANT_CONTEXT_ATTR` narrows a platform operator into that tenant's
    // directory without changing the session domain.
    if is_platform_domain_actor(user) {
        if let Some(tenant) = attrs_tenant_context(&user.user.attrs) {
            let tenant = validate_tenant_id(tenant)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            return Ok(Some(TenantAccess::Tenant(tenant)));
        }
        return Ok(Some(TenantAccess::All));
    }
    match scope {
        TenantScope::Single => Ok(Some(TenantAccess::Tenant(SINGLE_TENANT_ID.into()))),
        TenantScope::Multi => {
            if is_super_admin_actor(user) {
                return Ok(Some(match attrs_tenant_context(&user.user.attrs) {
                    Some(tenant) => {
                        let tenant = validate_tenant_id(tenant)
                            .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
                        TenantAccess::Tenant(tenant)
                    }
                    None => TenantAccess::All,
                }));
            }
            let raw = attrs_tenant(&user.user.attrs)
                .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
            let tenant = validate_tenant_id(raw)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            Ok(Some(TenantAccess::Tenant(tenant)))
        }
    }
}

/// Whether `target` is addressable. `All` sees everything; a missing target
/// tenant stays invisible to a tenant-scoped actor (fail closed).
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
/// - single → always `default`
/// - multi + platform admin → requested tenant, else the selected context, else
///   the actor's own tenant; a missing target is `tenant_required`
/// - multi + tenant actor → own tenant only; a different requested value is
///   `tenant_mismatch`
pub fn resolve_write_tenant(
    user: &CurrentUser,
    scope: &TenantScope,
    requested: Option<&str>,
) -> Result<Option<String>, WebError> {
    match scope {
        TenantScope::Single => Ok(Some(SINGLE_TENANT_ID.into())),
        TenantScope::Multi => {
            let requested = requested
                .map(|value| {
                    validate_tenant_id(value)
                        .map_err(|_| WebError::BadRequest("tenant_invalid".into()))
                })
                .transpose()?;
            if is_super_admin_actor(user) {
                let selected = requested
                    .or_else(|| attrs_tenant_context(&user.user.attrs).map(str::to_string))
                    .or_else(|| attrs_tenant(&user.user.attrs).map(str::to_string));
                return selected
                    .map(Some)
                    .ok_or_else(|| WebError::Forbidden("tenant_required".into()));
            }
            let raw = attrs_tenant(&user.user.attrs)
                .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
            let own = validate_tenant_id(raw)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            match requested {
                None => Ok(Some(own)),
                Some(tenant) if tenant == own => Ok(Some(own)),
                Some(_) => Err(WebError::Forbidden("tenant_mismatch".into())),
            }
        }
    }
}

/// Guard shared configuration writes (roles, menus).
///
/// In multi mode only platform administrators hold the cross-tenant wildcard;
/// every other actor is confined to tenant-scoped resources. Single mode has
/// one tenant, so ordinary permission checks elsewhere are enough.
pub fn require_platform_admin(user: &CurrentUser, scope: &TenantScope) -> Result<(), WebError> {
    if !scope.is_multi() {
        return Ok(());
    }
    if is_super_admin_actor(user) {
        Ok(())
    } else {
        Err(WebError::Forbidden("platform_admin_required".into()))
    }
}

/// Validate a membership's role assignment (ADR-031 §5).
///
/// Every id must be a `forge_roles` row **of that tenant**. Platform role
/// templates are blueprints, never assignable, so a template id is simply an
/// unknown role id here; a role id of another tenant is equally unknown. The
/// check lives in the store path (not only in the UI) so no caller can write a
/// cross-tenant or template id into `forge_user_tenants.role_ids`.
pub async fn validate_tenant_role_ids(
    catalog: &dyn crate::catalog::CatalogStore,
    tenant_id: &str,
    role_ids: &[String],
) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for id in role_ids {
        if !seen.insert(id.as_str()) {
            continue;
        }
        if catalog
            .get_role(tenant_id.to_string(), id.clone())
            .await?
            .is_none()
        {
            return Err(format!("membership.role.unknown: {id}"));
        }
    }
    Ok(())
}

/// Deployment membership may only reference deployment-scope roles.
pub async fn validate_deployment_role_ids(
    catalog: &dyn crate::catalog::CatalogStore,
    role_ids: &[String],
) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for id in role_ids {
        if !seen.insert(id.as_str()) {
            continue;
        }
        match catalog.get_platform_role(id.clone()).await? {
            Some(role) if role.scope == crate::catalog::RoleScope::Deployment => {}
            Some(_) => {
                return Err(format!("membership.role.not_deployment: {id}"));
            }
            None => {
                return Err(format!("membership.role.unknown: {id}"));
            }
        }
    }
    Ok(())
}

/// Role ids a membership may hold: the tenant roles it already references,
/// filtered to rows that still exist in that tenant.
pub async fn live_membership_role_ids(
    catalog: &dyn crate::catalog::CatalogStore,
    tenant_id: &str,
    role_ids: &[String],
) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(role_ids.len());
    for id in role_ids {
        if catalog
            .get_role(tenant_id.to_string(), id.clone())
            .await?
            .is_some()
        {
            out.push(id.clone());
        }
    }
    Ok(out)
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

                is_super_admin: false,
            },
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

    /// Platform operator: the `is_super_admin` flag is the only wildcard
    /// authority (ADR-031 §5).
    fn platform_actor(tenant: Option<&str>) -> CurrentUser {
        let mut actor = actor(&[], tenant);
        actor.user.is_super_admin = true;
        actor
    }

    const SINGLE: TenantScope = TenantScope::Single;
    const MULTI: TenantScope = TenantScope::Multi;

    #[test]
    fn single_mode_stamps_default_for_everyone() {
        let access = actor_access(&actor(&[], None), &SINGLE).unwrap();
        assert_eq!(access, Some(TenantAccess::Tenant(SINGLE_TENANT_ID.into())));
        assert!(access_visible(access.as_ref(), Some(SINGLE_TENANT_ID)));
        assert!(!access_visible(access.as_ref(), Some("a")));
        assert_eq!(
            resolve_write_tenant(&actor(&[], None), &SINGLE, Some("a")).unwrap(),
            Some(SINGLE_TENANT_ID.into())
        );
        assert!(require_platform_admin(&actor(&[], None), &SINGLE).is_ok());
    }

    #[test]
    fn multi_mode_scopes_tenant_actors() {
        let actor = actor(&["system.user.access"], Some("a"));
        let access = actor_access(&actor, &MULTI).unwrap();
        assert_eq!(access, Some(TenantAccess::Tenant("a".into())));
        assert!(access_visible(access.as_ref(), Some("a")));
        assert!(!access_visible(access.as_ref(), Some("b")));
        assert!(!access_visible(access.as_ref(), None));
        assert_eq!(access_filter(access.as_ref()), Some("a"));
        assert_eq!(
            resolve_write_tenant(&actor, &MULTI, None).unwrap(),
            Some("a".into())
        );
        assert!(matches!(
            resolve_write_tenant(&actor, &MULTI, Some("b")).unwrap_err(),
            WebError::Forbidden(msg) if msg == "tenant_mismatch"
        ));
    }

    #[test]
    fn multi_missing_tenant_fails_closed() {
        assert!(matches!(
            actor_access(&actor(&["system.user.access"], None), &MULTI).unwrap_err(),
            WebError::Forbidden(msg) if msg == "tenant_required"
        ));
        assert!(matches!(
            resolve_write_tenant(&actor(&["system.user.access"], None), &MULTI, None)
                .unwrap_err(),
            WebError::Forbidden(msg) if msg == "tenant_required"
        ));
    }

    #[test]
    fn platform_domain_sees_deployment_directory_until_a_context_is_selected() {
        let admin = platform_actor(Some("default"));
        let access = actor_access(&admin, &MULTI).unwrap();
        assert_eq!(access, Some(TenantAccess::All));
        // `All` is the control-shell directory (deployment members), not a
        // cross-tenant peek — visibility of a tenant id stays true for access
        // predicates that only check the access enum.
        assert!(access_visible(access.as_ref(), Some("b")));

        let mut with_context = platform_actor(Some("default"));
        with_context
            .user
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "tenant-b");
        with_context
            .identity
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "tenant-b");
        let access = actor_access(&with_context, &MULTI).unwrap();
        assert_eq!(access, Some(TenantAccess::Tenant("tenant-b".into())));
        assert_eq!(
            resolve_write_tenant(&with_context, &MULTI, None).unwrap(),
            Some("tenant-b".into())
        );
    }

    #[test]
    fn multi_mode_reserves_shared_writes_to_platform_admins() {
        assert!(require_platform_admin(&platform_actor(Some("default")), &MULTI).is_ok());
        // A `*` permission without the flag is not platform authority.
        assert!(require_platform_admin(&actor(&["*"], Some("default")), &MULTI).is_err());
        assert!(matches!(
            require_platform_admin(&actor(&["system.role.update"], Some("default")), &MULTI)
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
