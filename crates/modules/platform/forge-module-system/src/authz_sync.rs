//! Permission/scope materialization and propagation (ADR-031 §5, ADR-028 D6).
//!
//! Role grants live on menu nodes (RBAC v2), so a user's effective authorization
//! has to be **materialized** whenever a role, menu or membership changes:
//!
//! - onto the **membership** (`forge_user_tenants.permissions`): the codes the
//!   membership's own tenant roles grant. This is the authoritative cache;
//!   `forge_user_tenants.role_ids` never carries a template id.
//! - onto the **account** (`forge_users.permissions` + data-scope attrs): the
//!   framework reads it on every authenticated request, so it mirrors the union
//!   over the account's active memberships. Platform operators
//!   (`is_super_admin`) hold no membership and keep their flag authority.
//!
//! Every write bumps `perm_version` once and then revokes the user's sessions —
//! that combination is the atomic unit session validation depends on.

use crate::catalog::{CatalogStore, MembershipStatus, UserTenantMembership};
use crate::role_model::{effective_scope, DataScope, RoleStatus, SCOPE_ATTR, SCOPE_DEPTS_ATTR};
use forge_auth::{UserDirectory, UserStatus};
use forge_kernel::core::SessionInvalidation;
use std::collections::{BTreeMap, BTreeSet};

/// Materialized data scope of a user: the widest scope across active roles plus
/// the department ids when that scope is `custom`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeAttrs {
    pub data_scope: DataScope,
    pub dept_ids: Vec<String>,
}

impl Default for ScopeAttrs {
    fn default() -> Self {
        Self {
            data_scope: DataScope::SelfOnly,
            dept_ids: Vec::new(),
        }
    }
}

/// Resolve the authorization a set of roles of **one tenant** grants:
/// node-derived permission codes and the effective data scope. Role ids that do
/// not exist in `tenant_id` (template ids, foreign ids) are ignored.
pub async fn resolve_user_authz(
    catalog: &dyn CatalogStore,
    tenant_id: &str,
    role_ids: &[String],
) -> Result<(Vec<String>, ScopeAttrs), String> {
    let permissions = catalog
        .permissions_for_roles(tenant_id.to_string(), role_ids.to_vec())
        .await?;
    let mut roles = Vec::new();
    for id in role_ids {
        if let Some(role) = catalog.get_role(tenant_id.to_string(), id.clone()).await? {
            roles.push(role);
        }
    }
    let (data_scope, dept_ids) = effective_scope(&roles);
    Ok((
        permissions,
        ScopeAttrs {
            data_scope,
            dept_ids,
        },
    ))
}

/// Resolve the authorization a set of **deployment** roles grants: node-derived
/// permission codes and the effective data scope. Deleting a deployment role
/// prunes it from assignments on the next refresh.
pub async fn resolve_platform_user_authz(
    catalog: &dyn CatalogStore,
    role_ids: &[String],
) -> Result<(Vec<String>, ScopeAttrs), String> {
    let roles: Vec<crate::catalog::RoleRecord> = catalog
        .list_platform_roles()
        .await?
        .into_iter()
        .filter(|role| role_ids.iter().any(|id| id == &role.id))
        .collect();
    let menus = catalog.list_menus().await?;
    let permissions = crate::role_model::permissions_from_roles(&roles, &menus);
    let (data_scope, dept_ids) = effective_scope(&roles);
    Ok((
        permissions,
        ScopeAttrs {
            data_scope,
            dept_ids,
        },
    ))
}

/// Write permissions + scope attrs onto one account (single save), bump
/// `perm_version` by one and revoke its sessions. Returns whether anything
/// changed; an unchanged account is left untouched (no version bump, no
/// revocation) so propagation is idempotent.
///
/// `scope.dept_ids` is normalized (sorted + deduped) before it is compared and
/// written, so a caller that merely reorders the ids cannot cause a spurious
/// version bump.
pub async fn apply_user_authz(
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    user_id: &str,
    permissions: Vec<String>,
    scope: ScopeAttrs,
) -> Result<bool, String> {
    let ScopeAttrs {
        data_scope,
        mut dept_ids,
    } = scope;
    dept_ids.sort();
    dept_ids.dedup();
    let depts = dept_ids.join(",");
    let Some(mut account) = users.find_by_id(user_id).await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    let current_depts = account.attrs.get(SCOPE_DEPTS_ATTR).unwrap_or("");
    let changed = account.permissions != permissions
        || account.attrs.get(SCOPE_ATTR) != Some(data_scope.as_str())
        || current_depts != depts;
    if !changed {
        return Ok(false);
    }
    account.permissions = permissions;
    account.attrs.insert(SCOPE_ATTR, data_scope.as_str());
    if depts.is_empty() {
        account.attrs.remove(SCOPE_DEPTS_ATTR);
    } else {
        account.attrs.insert(SCOPE_DEPTS_ATTR, depts);
    }
    account.perm_version = account.perm_version.saturating_add(1);
    users.save(account).await.map_err(|e| e.to_string())?;
    let _ = inv.revoke_user_sessions(user_id).await;
    Ok(true)
}

/// Re-derive one membership's materialized `permissions` from its role ids
/// (tenant-scoped) and write it back when it differs.
///
/// Role ids that no longer exist in the tenant are dropped from the assignment
/// (a deleted role must not linger in `role_ids`).
pub async fn refresh_membership(
    catalog: &dyn CatalogStore,
    membership: &UserTenantMembership,
) -> Result<UserTenantMembership, String> {
    let mut next = membership.clone();
    if next.status != MembershipStatus::Active {
        next.permissions = Vec::new();
        catalog.save_membership(next.clone()).await?;
        return Ok(next);
    }
    // The tenant domain resolves its grants through tenant roles. A deployment
    // membership has no tenant to resolve against here; the platform-domain
    // materialization path owns it (it sums deployment roles, Task 3).
    let Some(tenant_id) = membership.tenant_id.clone() else {
        let platform_roles = catalog.list_platform_roles().await?;
        let live: BTreeSet<&str> = platform_roles.iter().map(|role| role.id.as_str()).collect();
        next.role_ids.retain(|id| live.contains(id.as_str()));
        let (permissions, _) = resolve_platform_user_authz(catalog, &next.role_ids).await?;
        next.permissions = permissions;
        if next.permissions != membership.permissions || next.role_ids != membership.role_ids {
            catalog.save_membership(next.clone()).await?;
        }
        return Ok(next);
    };
    next.role_ids =
        crate::tenant::live_membership_role_ids(catalog, &tenant_id, &next.role_ids).await?;
    let (permissions, _) = resolve_user_authz(catalog, &tenant_id, &next.role_ids).await?;
    next.permissions = permissions;
    if next.permissions != membership.permissions || next.role_ids != membership.role_ids {
        catalog.save_membership(next.clone()).await?;
    }
    Ok(next)
}

/// Re-materialize the account cache from the account's active memberships.
///
/// A platform operator keeps its flag authority and is skipped: it holds no
/// membership, and writing membership-derived codes over its row would erase
/// the `*` seed and lock the deployment console out.
pub async fn refresh_account_authz(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    user_id: &str,
) -> Result<bool, String> {
    let Some(account) = users.find_by_id(user_id).await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    // Deleted / disabled accounts are not in use: their authorization must not
    // be revived by a resync (re-enabling re-resolves through the user path).
    if account.deleted || account.status != UserStatus::Active {
        return Ok(false);
    }
    if account.is_super_admin {
        return Ok(false);
    }
    let memberships = catalog
        .list_active_memberships_for_user(user_id.to_string())
        .await?;
    let mut permissions: BTreeSet<String> = BTreeSet::new();
    let mut roles = Vec::new();
    let platform_roles = catalog.list_platform_roles().await?;
    for membership in &memberships {
        permissions.extend(membership.permissions.iter().cloned());
        match &membership.tenant_id {
            // A deployment membership resolves against deployment roles (the
            // platform-domain path); there is no tenant role store to query.
            None => {
                for role_id in &membership.role_ids {
                    if let Some(role) = platform_roles.iter().find(|role| &role.id == role_id) {
                        roles.push(role.clone());
                    }
                }
            }
            Some(tenant_id) => {
                for role_id in &membership.role_ids {
                    if let Some(role) = catalog
                        .get_role(tenant_id.clone(), role_id.clone())
                        .await?
                    {
                        roles.push(role);
                    }
                }
            }
        }
    }
    let (data_scope, dept_ids) = effective_scope(&roles);
    apply_user_authz(
        users,
        inv,
        user_id,
        permissions.into_iter().collect(),
        ScopeAttrs {
            data_scope,
            dept_ids,
        },
    )
    .await
}

/// Re-materialize every active membership of `tenant_id` that holds `role_id`,
/// then refresh those accounts.
pub async fn resync_role_holders(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    tenant_id: &str,
    role_id: &str,
) -> Result<usize, String> {
    let memberships = catalog
        .list_memberships_for_tenant(tenant_id.to_string())
        .await?;
    let mut changed = 0;
    for membership in memberships
        .iter()
        .filter(|m| m.role_ids.iter().any(|id| id == role_id))
    {
        refresh_membership(catalog, membership).await?;
        if refresh_account_authz(catalog, users, inv, &membership.user_id).await? {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Re-materialize every **platform** membership holding a deployment role,
/// then refresh those accounts.
pub async fn resync_platform_role_holders(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    role_id: &str,
) -> Result<usize, String> {
    let mut changed = 0;
    for membership in catalog
        .list_platform_memberships()
        .await?
        .into_iter()
        .filter(|m| m.role_ids.iter().any(|id| id == role_id))
    {
        refresh_membership(catalog, &membership).await?;
        if refresh_account_authz(catalog, users, inv, &membership.user_id).await? {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Strip a deleted deployment role from platform memberships and
/// re-materialize their authorization.
pub async fn resync_platform_role_holders_after_removal(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    role_id: &str,
) -> Result<(), String> {
    let memberships = catalog.list_platform_memberships().await?;
    strip_role_and_refresh(catalog, users, inv, memberships, role_id).await
}

/// Strip a deleted tenant role from the memberships of `tenant_id` and
/// re-materialize their authorization.
pub async fn resync_role_holders_after_removal(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    tenant_id: &str,
    role_id: &str,
) -> Result<(), String> {
    let memberships = catalog.list_memberships_for_tenant(tenant_id.to_string()).await?;
    strip_role_and_refresh(catalog, users, inv, memberships, role_id).await
}

/// Strip a tenant role from its holders and then delete the row.
///
/// The pair is always written in this order — strip and re-materialize first,
/// delete second — so no membership keeps an id pointing at a role that no
/// longer exists and no session survives with its grants. Every tenant-role
/// delete path (console delete, product sync, tenant unassignment cascade) goes
/// through here rather than repeating the two calls.
pub async fn delete_role_with_holders(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    tenant_id: &str,
    role_id: &str,
) -> Result<(), String> {
    resync_role_holders_after_removal(catalog, users, inv, tenant_id, role_id).await?;
    catalog
        .delete_role(tenant_id.to_string(), role_id.to_string())
        .await
}

/// Drop `role_id` from each of `memberships` and re-materialize its holder.
///
/// The strip is persisted **before** the refresh: a role that granted no
/// permission would otherwise re-materialize to an identical membership and
/// leave the deleted id dangling in `role_ids`.
async fn strip_role_and_refresh(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    memberships: Vec<UserTenantMembership>,
    role_id: &str,
) -> Result<(), String> {
    for mut membership in memberships {
        if !membership.role_ids.iter().any(|id| id == role_id) {
            continue;
        }
        membership.role_ids.retain(|id| id != role_id);
        catalog.save_membership(membership.clone()).await?;
        refresh_membership(catalog, &membership).await?;
        refresh_account_authz(catalog, users, inv, &membership.user_id).await?;
    }
    Ok(())
}

/// Re-materialize every membership holding a role that carries `menu_id`
/// (menu definitions are global, so every tenant is affected).
pub async fn resync_menu_holders(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    menu_id: &str,
) -> Result<usize, String> {
    let mut handled: BTreeSet<(String, Option<String>)> = BTreeSet::new();
    let mut changed = 0;
    for role in catalog
        .list_all_roles()
        .await?
        .into_iter()
        .filter(|role| role.menu_ids.iter().any(|id| id == menu_id))
    {
        // Deployment roles are held by platform memberships (tenant_id NULL);
        // tenant roles by that tenant's memberships.
        let listed = match role.tenant_id.clone() {
            Some(tenant_id) => catalog.list_memberships_for_tenant(tenant_id).await?,
            None => catalog.list_platform_memberships().await?,
        };
        for membership in listed
            .into_iter()
            .filter(|m| m.role_ids.iter().any(|id| id == &role.id))
        {
            if !handled.insert((membership.user_id.clone(), membership.tenant_id.clone())) {
                continue;
            }
            refresh_membership(catalog, &membership).await?;
            if refresh_account_authz(catalog, users, inv, &membership.user_id).await? {
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// Re-materialize every membership, then every active account (deleted /
/// disabled users are skipped: their authorization is not in use and must not be
/// revived; re-enabling an account re-resolves through the user-update path).
pub async fn resync_all_users(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
) -> Result<usize, String> {
    let active: BTreeSet<String> = users
        .list()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|u| !u.deleted && u.status == UserStatus::Active)
        .map(|u| u.id)
        .collect();
    let mut memberships_by_user: BTreeMap<String, Vec<UserTenantMembership>> = BTreeMap::new();
    for membership in catalog.list_all_memberships().await? {
        memberships_by_user
            .entry(membership.user_id.clone())
            .or_default()
            .push(membership);
    }
    let mut changed = 0;
    for (user_id, memberships) in &memberships_by_user {
        for membership in memberships {
            refresh_membership(catalog, membership).await?;
        }
        if !active.contains(user_id) {
            continue;
        }
        if refresh_account_authz(catalog, users, inv, user_id).await? {
            changed += 1;
        }
    }
    // Active accounts without any membership: their account cache must not keep
    // codes derived from a membership that was removed.
    for user_id in &active {
        if memberships_by_user.contains_key(user_id) {
            continue;
        }
        if refresh_account_authz(catalog, users, inv, user_id).await? {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Ids of every builtin role, deployment-wide (tenant copies included).
pub async fn builtin_role_ids(catalog: &dyn CatalogStore) -> Result<BTreeSet<String>, String> {
    Ok(catalog
        .list_all_roles()
        .await?
        .into_iter()
        .filter(|r| r.builtin)
        .map(|r| r.id)
        .collect())
}

/// Ids of active users that are super administrators: the platform flag, or a
/// membership holding an **active builtin tenant role** (that tenant's admin).
///
/// The answer is deployment-wide by ruling R12: removing a tenant's last super
/// is only refused when it is also the deployment's last one.
pub async fn super_admin_ids(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
) -> Result<Vec<String>, String> {
    let builtin: BTreeSet<String> = catalog
        .list_all_roles()
        .await?
        .into_iter()
        .filter(|r| r.builtin && r.status == RoleStatus::Active)
        .map(|r| r.id)
        .collect();
    let mut holders: BTreeSet<String> = BTreeSet::new();
    for membership in catalog.list_all_memberships().await? {
        if membership.status != MembershipStatus::Active {
            continue;
        }
        if membership.role_ids.iter().any(|id| builtin.contains(id)) {
            holders.insert(membership.user_id);
        }
    }
    let mut out = Vec::new();
    for account in users.list().await.map_err(|e| e.to_string())? {
        if account.deleted || account.status != UserStatus::Active {
            continue;
        }
        if account.is_super_admin || holders.contains(&account.id) {
            out.push(account.id);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{MemoryCatalog, RoleRecord, RoleStore};

    fn role(id: &str, tenant: &str, builtin: bool) -> RoleRecord {
        RoleRecord {
            id: id.into(),
            tenant_id: Some(tenant.into()),
            builtin,
            ..RoleRecord::default()
        }
    }

    #[tokio::test]
    async fn effective_scope_of_membership_roles() {
        let catalog = MemoryCatalog::new();
        catalog
            .save_role(RoleRecord {
                data_scope: DataScope::Dept,
                ..role("r1", "t1", false)
            })
            .await
            .unwrap();
        let (codes, scope) = resolve_user_authz(&catalog, "t1", &["r1".into()])
            .await
            .unwrap();
        assert!(codes.is_empty());
        assert_eq!(scope.data_scope, DataScope::Dept);
        assert!(scope.dept_ids.is_empty());
    }

    #[tokio::test]
    async fn other_tenant_role_ids_are_ignored() {
        let catalog = MemoryCatalog::new();
        catalog
            .save_role(RoleRecord {
                data_scope: DataScope::All,
                builtin: true,
                ..role("r1", "t1", true)
            })
            .await
            .unwrap();
        // Same id, different tenant: nothing resolves.
        let (codes, scope) = resolve_user_authz(&catalog, "t2", &["r1".into()])
            .await
            .unwrap();
        assert!(codes.is_empty());
        assert_eq!(scope.data_scope, DataScope::SelfOnly);
        // In its own tenant the builtin role is the tenant wildcard.
        let (codes, _) = resolve_user_authz(&catalog, "t1", &["r1".into()])
            .await
            .unwrap();
        assert_eq!(codes, vec!["*".to_string()]);
    }
}
