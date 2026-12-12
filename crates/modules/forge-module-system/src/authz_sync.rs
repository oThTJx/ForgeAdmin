//! Permission/scope materialization and propagation.
//!
//! Role grants live on menu nodes (RBAC v2), so a user's effective authorization
//! has to be **materialized** onto the account (permission codes + `data_scope`
//! attrs) whenever a role, menu or user-role assignment changes. Every helper
//! here writes the account exactly once, bumps `perm_version` once and then
//! revokes the user's sessions — that combination is the atomic unit session
//! validation depends on.
//!
//! Propagation reads the assignment table **once** (`list_user_extras`) and
//! skips accounts that are `deleted` or not [`UserStatus::Active`]: a disabled
//! account must not be materialized, and re-enabling it re-resolves through the
//! user-update path.

use crate::catalog::{CatalogStore, UserProfileExtra};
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

/// Resolve the authorization a set of roles grants: node-derived permission
/// codes and the effective data scope.
pub async fn resolve_user_authz(
    catalog: &dyn CatalogStore,
    role_ids: &[String],
) -> Result<(Vec<String>, ScopeAttrs), String> {
    let permissions = catalog.permissions_for_roles(role_ids.to_vec()).await?;
    let mut roles = Vec::new();
    for id in role_ids {
        if let Some(role) = catalog.get_role(id.clone()).await? {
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

/// Ids of every role marked `builtin` — **no status filter**: the caller decides
/// whether a disabled builtin role still counts (super-admin checks require an
/// active one).
pub async fn builtin_role_ids(catalog: &dyn CatalogStore) -> Result<BTreeSet<String>, String> {
    Ok(catalog
        .list_roles()
        .await?
        .into_iter()
        .filter(|r| r.builtin)
        .map(|r| r.id)
        .collect())
}

/// Ids of accounts eligible for materialization: not deleted and active.
async fn active_user_ids(users: &dyn UserDirectory) -> Result<BTreeSet<String>, String> {
    Ok(users
        .list()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|u| !u.deleted && u.status == UserStatus::Active)
        .map(|u| u.id)
        .collect())
}

/// Assignment rows of eligible accounts, read with a single `list_user_extras`.
async fn active_extras(
    catalog: &dyn CatalogStore,
    active: &BTreeSet<String>,
) -> Result<Vec<(String, UserProfileExtra)>, String> {
    Ok(catalog
        .list_user_extras()
        .await?
        .into_iter()
        .filter(|(user_id, _)| active.contains(user_id))
        .collect())
}

/// Invert [`active_extras`] into `role_id -> row indices`.
fn holders_by_role(extras: &[(String, UserProfileExtra)]) -> BTreeMap<&str, Vec<usize>> {
    let mut out: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (idx, (_, extra)) in extras.iter().enumerate() {
        for role_id in &extra.role_ids {
            out.entry(role_id.as_str()).or_default().push(idx);
        }
    }
    out
}

/// Re-materialize every **active, non-deleted** holder of `role_id`; returns how
/// many accounts changed.
///
/// The assignment table is scanned once (`list_user_extras`) and inverted into
/// `role_id -> users`, so the cost is one pass over the extras rather than one
/// full user scan per role.
pub async fn resync_role_holders(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    role_id: &str,
) -> Result<usize, String> {
    let active = active_user_ids(users).await?;
    let extras = active_extras(catalog, &active).await?;
    let holders = holders_by_role(&extras);
    let Some(indices) = holders.get(role_id) else {
        return Ok(0);
    };
    let mut changed = 0;
    for &idx in indices {
        let (user_id, extra) = &extras[idx];
        let (perms, scope) = resolve_user_authz(catalog, &extra.role_ids).await?;
        if apply_user_authz(users, inv, user_id, perms, scope).await? {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Re-materialize every **active, non-deleted** holder of the roles that carry
/// `menu_id`; returns how many accounts changed (a user holding two affected
/// roles counts once).
///
/// One `list_user_extras` pass feeds the whole role set, so the scan is not
/// repeated per role.
pub async fn resync_menu_holders(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
    menu_id: &str,
) -> Result<usize, String> {
    let role_ids = catalog.roles_for_menu(menu_id.to_string()).await?;
    if role_ids.is_empty() {
        return Ok(0);
    }
    let active = active_user_ids(users).await?;
    let extras = active_extras(catalog, &active).await?;
    let holders = holders_by_role(&extras);
    let mut handled: BTreeSet<usize> = BTreeSet::new();
    let mut changed = 0;
    for role_id in &role_ids {
        let Some(indices) = holders.get(role_id.as_str()) else {
            continue;
        };
        for &idx in indices {
            if !handled.insert(idx) {
                continue;
            }
            let (user_id, extra) = &extras[idx];
            let (perms, scope) = resolve_user_authz(catalog, &extra.role_ids).await?;
            if apply_user_authz(users, inv, user_id, perms, scope).await? {
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// Re-materialize every active account (deleted / disabled users are skipped in
/// the same way as the holder resyncs: their authorization is not in use and
/// must not be revived; re-enabling an account re-resolves through the
/// user-update path); returns how many accounts changed.
///
/// **Accounts without roles keep their direct grants.** Such an account can
/// carry permission codes directly on the account (`permissions`) without any
/// role assignment. Deriving from an empty role set would silently strip them on
/// the next authorization pass, so such an account is left untouched (permissions
/// and scope stay as stored) and reported with a warning. Those grants are
/// preserved but not menu-visible until an operator assigns a role, at which
/// point this pass derives the authorization from the roles.
pub async fn resync_all_users(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
    inv: &dyn SessionInvalidation,
) -> Result<usize, String> {
    let mut active: BTreeSet<String> = BTreeSet::new();
    let mut direct_grants: BTreeSet<String> = BTreeSet::new();
    for account in users.list().await.map_err(|e| e.to_string())? {
        if account.deleted || account.status != UserStatus::Active {
            continue;
        }
        if !account.permissions.is_empty() {
            direct_grants.insert(account.id.clone());
        }
        active.insert(account.id);
    }
    let extras: BTreeMap<String, Vec<String>> = catalog
        .list_user_extras()
        .await?
        .into_iter()
        .map(|(user_id, extra)| (user_id, extra.role_ids))
        .collect();
    let no_roles: Vec<String> = Vec::new();
    let mut changed = 0;
    let mut preserved_direct = 0usize;
    for user_id in active {
        let role_ids = extras.get(&user_id).unwrap_or(&no_roles);
        if role_ids.is_empty() && direct_grants.contains(&user_id) {
            preserved_direct += 1;
            tracing::warn!(
                user_id = %user_id,
                "authorization backfill: account has direct permission grants and no \
                 role; keeping them untouched (not menu-visible until a role is assigned)"
            );
            continue;
        }
        let (perms, scope) = resolve_user_authz(catalog, role_ids).await?;
        if apply_user_authz(users, inv, &user_id, perms, scope).await? {
            changed += 1;
        }
    }
    if preserved_direct > 0 {
        tracing::warn!(
            count = preserved_direct,
            "authorization backfill preserved direct permission grants on role-less accounts; \
             assign a role to make them menu-visible"
        );
    }
    Ok(changed)
}

/// Ids of active users holding an **active builtin** role (super administrators).
///
/// One `list_user_extras` pass supplies the role assignments (mirroring
/// [`resync_role_holders`]) instead of a per-user `get_user_extra` round trip.
/// The answer is **deployment-wide** by ruling R12: tenants share one
/// super-administrator pool, so removing a tenant's last super is only refused
/// when it is also the deployment's last one.
pub async fn super_admin_ids(
    catalog: &dyn CatalogStore,
    users: &dyn UserDirectory,
) -> Result<Vec<String>, String> {
    let builtin: BTreeSet<String> = catalog
        .list_roles()
        .await?
        .into_iter()
        .filter(|r| r.builtin && r.status == RoleStatus::Active)
        .map(|r| r.id)
        .collect();
    if builtin.is_empty() {
        return Ok(Vec::new());
    }
    let roles_by_user: BTreeMap<String, Vec<String>> = catalog
        .list_user_extras()
        .await?
        .into_iter()
        .map(|(user_id, extra)| (user_id, extra.role_ids))
        .collect();
    let mut out = Vec::new();
    for account in users.list().await.map_err(|e| e.to_string())? {
        if account.deleted || account.status != UserStatus::Active {
            continue;
        }
        if roles_by_user
            .get(&account.id)
            .is_some_and(|role_ids| role_ids.iter().any(|r| builtin.contains(r)))
        {
            out.push(account.id);
        }
    }
    Ok(out)
}
