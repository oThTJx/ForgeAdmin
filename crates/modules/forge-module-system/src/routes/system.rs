//! System catalog routes: roles, menus, departments, dictionaries, parameters.

use super::{
    page_records, require_any_perm, require_perm, SharedCatalog, SharedInvalidation,
    SharedPermissionCodes, SharedUsers,
};
use crate::authz_sync::{
    apply_user_authz, resolve_user_authz, resync_menu_holders, resync_role_holders,
};
use crate::catalog::{
    DeptRecord, DictItemRecord, DictTypeRecord, MenuRecord, MenuWrite, ParamRecord, RoleRecord,
};
use crate::menu_tree::{authorized_menu_tree, build_menu_tree};
use crate::menu_validate::{validate_menu, validate_menu_delete};
use crate::role_model::{validate_role_grants, DataScope, RoleStatus};
use crate::tenant::{
    access_filter, access_visible, actor_access, require_platform_admin, resolve_write_tenant,
    SharedTenantScope,
};
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_web_axum::WebError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Machine-readable code for a department parent that does not exist or belongs
/// to another tenant (surfaced as a 400).
const DEPT_PARENT_INVALID: &str = "dept.parent.invalid";

//    roles
pub(super) async fn list_roles(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let mut roles = catalog.list_roles().await.map_err(WebError::Internal)?;
    // Stable operator-defined order: display sort, then age, then id.
    roles.sort_by(|a, b| {
        a.sort
            .cmp(&b.sort)
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    let (data, total) = page_records(roles, &params)?;
    Ok(Json(json!({ "data": data, "total": total })))
}

/// Server-side role shape rules (the same for create and update).
fn validate_role_shape(role: &RoleRecord) -> Result<(), String> {
    if role.name.trim().is_empty() {
        return Err("role.name.required".into());
    }
    if role.name.chars().count() > 64 {
        return Err("role.name.too_long".into());
    }
    if role.sort < 0 {
        return Err("role.sort.invalid".into());
    }
    if role.data_scope == DataScope::Custom && role.dept_ids.is_empty() {
        return Err("role.scope_depts.required".into());
    }
    if role.data_scope != DataScope::Custom && !role.dept_ids.is_empty() {
        return Err("role.scope_depts.unexpected".into());
    }
    Ok(())
}

/// Scope writes must name real departments and may not exceed the actor.
async fn validate_role_scope(
    user: &CurrentUser,
    role: &RoleRecord,
    catalog: &dyn crate::catalog::CatalogStore,
) -> Result<(), WebError> {
    if !role.dept_ids.is_empty() {
        let known: BTreeSet<String> = catalog
            .list_depts()
            .await
            .map_err(WebError::Internal)?
            .into_iter()
            .map(|d| d.id)
            .collect();
        for id in &role.dept_ids {
            if !known.contains(id) {
                return Err(WebError::BadRequest(format!(
                    "role.scope_depts.unknown: {id}"
                )));
            }
        }
    }
    crate::validate_scope_escalation(
        &user.user.permissions,
        &user.user.attrs,
        role.data_scope,
        &role.dept_ids,
    )
    .map_err(WebError::Forbidden)
}

/// POST creates only: the client may not choose the id (that would let it
/// overwrite an existing role) and `builtin` / timestamps are server-owned.
pub(super) async fn save_role(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    require_platform_admin(&user, &scope)?;
    if !role.id.is_empty() {
        return Err(WebError::BadRequest("client_id_forbidden".into()));
    }
    role.id = Uuid::new_v4().to_string();
    role.builtin = false;
    role.created_at = forge_auth::unix_now();
    role.updated_at = role.created_at;
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    validate_role_grants(
        &user.user.permissions,
        published.as_slice(),
        &menus,
        &role.menu_ids,
    )
    .map_err(WebError::Forbidden)?;
    validate_role_scope(&user, &role, &*catalog).await?;
    catalog
        .save_role(role.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.roles",
        Some(&role.id),
        "create",
        None,
        serde_json::to_value(&role).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": role })))
}

pub(super) async fn delete_role(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.delete")?;
    require_platform_admin(&user, &scope)?;
    let before = catalog
        .get_role(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if before.builtin {
        return Err(WebError::Forbidden("builtin_role_immutable".into()));
    }
    // Strip the role from holders and re-materialize their authorization before
    // deleting the row, so no session keeps permissions of a deleted role.
    for account in users.list().await.map_err(WebError::from)? {
        let mut extra = catalog
            .get_user_extra(account.id.clone())
            .await
            .map_err(WebError::Internal)?;
        if !extra.role_ids.iter().any(|r| r == &id) {
            continue;
        }
        extra.role_ids.retain(|r| r != &id);
        catalog
            .set_user_extra(account.id.clone(), extra.clone())
            .await
            .map_err(WebError::Internal)?;
        let (permissions, scope_attrs) = resolve_user_authz(&*catalog, &extra.role_ids)
            .await
            .map_err(WebError::Internal)?;
        apply_user_authz(&*users, &*inv, &account.id, permissions, scope_attrs)
            .await
            .map_err(WebError::Internal)?;
    }
    catalog
        .delete_role(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.roles",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn list_permission_codes(
    user: CurrentUser,
    State(codes): State<SharedPermissionCodes>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    Ok(Json(json!({ "data": codes.as_slice() })))
}

//    menus
pub(super) async fn list_menus_admin(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_any_perm(&user, &["system.menu.access", "system.role.access"])?;
    let mut menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    menus.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    let total = menus.len();
    Ok(Json(json!({ "data": menus, "total": total })))
}

pub(super) async fn menus_tree(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    let extra = catalog
        .get_user_extra(user.user.id.clone())
        .await
        .map_err(WebError::Internal)?;
    let roles = catalog.list_roles().await.map_err(WebError::Internal)?;
    let granted: BTreeSet<String> = roles
        .iter()
        .filter(|role| role.status == RoleStatus::Active)
        .filter(|role| extra.role_ids.iter().any(|id| id == &role.id))
        .flat_map(|role| role.menu_ids.iter().cloned())
        .collect();
    // A builtin role means "every node" — but only for the accounts holding it.
    let wildcard = roles.iter().any(|role| {
        role.status == RoleStatus::Active
            && role.builtin
            && extra.role_ids.iter().any(|id| id == &role.id)
    }) || permissions_grant(user.user.permissions.iter().map(String::as_str), "*");
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let tree = authorized_menu_tree(&user.user.permissions, &granted, wildcard, all);
    Ok(Json(json!({ "data": tree })))
}

/// Full menu forest **including buttons**, for the role editor to grant nodes.
pub(super) async fn permission_tree(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let mut menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    menus.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    Ok(Json(json!({ "data": build_menu_tree(&menus) })))
}

/// A menu node's `permission` is a *grant*: holder resync materializes it onto
/// every account holding a role that carries the node, outside
/// `validate_role_grants`. So a node may only publish a code from the catalog;
/// `*` is reserved for builtin roles and never spelled on a node.
fn validate_menu_permission(menu: &MenuRecord, published: &[String]) -> Result<(), WebError> {
    let Some(code) = menu.permission.as_deref() else {
        return Ok(());
    };
    if code.trim() == "*" {
        return Err(WebError::BadRequest("menu.permission.invalid".into()));
    }
    if !published.iter().any(|p| p == code) {
        return Err(WebError::BadRequest(format!(
            "menu.permission.unknown:{code}"
        )));
    }
    Ok(())
}

pub(super) async fn save_menu(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(write): Json<MenuWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    // Menus are shared configuration: visible to every tenant, so in required
    // mode only a platform administrator may change them.
    require_platform_admin(&user, &scope)?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let id = Uuid::new_v4().to_string();
    let menu = write.into_record(id, None, true);
    validate_menu(&menu, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    validate_menu_permission(&menu, published.as_slice())?;
    catalog
        .save_menu(menu.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        Some(&menu.id),
        "create",
        None,
        serde_json::to_value(&menu).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": menu })))
}

pub(super) async fn save_menu_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(write): Json<MenuWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    require_platform_admin(&user, &scope)?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let before = all.iter().find(|m| m.id == id).cloned();
    let Some(existing) = before.clone() else {
        return Err(WebError::NotFound);
    };
    let menu = write.into_record(id.clone(), existing.owner_id.clone(), true);
    validate_menu(&menu, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    validate_menu_permission(&menu, published.as_slice())?;
    // Permission codes hang off the node, and a `dir` never grants one: either
    // edit changes the derived set of every role carrying this node.
    let authorization_changed =
        existing.permission != menu.permission || existing.menu_type != menu.menu_type;
    catalog
        .save_menu(menu.clone())
        .await
        .map_err(WebError::Internal)?;
    if authorization_changed {
        resync_menu_holders(&*catalog, &*users, &*inv, &menu.id)
            .await
            .map_err(WebError::Internal)?;
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        Some(&menu.id),
        "update",
        serde_json::to_value(&existing).ok(),
        serde_json::to_value(&menu).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": menu })))
}

pub(super) async fn delete_menu(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.delete")?;
    require_platform_admin(&user, &scope)?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let Some(before) = all.iter().find(|m| m.id == id).cloned() else {
        return Err(WebError::NotFound);
    };
    validate_menu_delete(&before, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    // Capture carriers first: the delete strips the node from their `menu_ids`.
    let carriers = catalog
        .roles_for_menu(id.clone())
        .await
        .map_err(WebError::Internal)?;
    catalog
        .delete_menu(id.clone())
        .await
        .map_err(WebError::Internal)?;
    for role_id in &carriers {
        resync_role_holders(&*catalog, &*users, &*inv, role_id)
            .await
            .map_err(WebError::Internal)?;
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Serialize)]
pub(super) struct ReorderMenus {
    pub parent_id: Option<String>,
    pub ordered_ids: Vec<String>,
}

pub(super) async fn reorder_menus(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(body): Json<ReorderMenus>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    require_platform_admin(&user, &scope)?;
    catalog
        .reorder_menus(body.parent_id.clone(), body.ordered_ids.clone())
        .await
        .map_err(WebError::BadRequest)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        None,
        "reorder",
        None,
        serde_json::to_value(&body).ok(),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

//    depts
pub(super) async fn list_depts(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.access")?;
    let access = actor_access(&user, &scope)?;
    let tenant_filter = access_filter(access.as_ref());
    // Filter **before** paging so `total` describes the visible tenants.
    let depts: Vec<DeptRecord> = catalog
        .list_depts()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .filter(|d| tenant_filter.is_none() || d.tenant_id.as_deref() == tenant_filter)
        .collect();
    let (data, total) = page_records(depts, &params)?;
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn save_dept(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.update")?;
    let access = actor_access(&user, &scope)?;
    if dept.id.is_empty() {
        dept.id = Uuid::new_v4().to_string();
    }
    let before = catalog
        .get_dept(dept.id.clone())
        .await
        .map_err(WebError::Internal)?;
    // A department of another tenant is not addressable: report it as missing so
    // the caller cannot overwrite (or probe) it.
    if let Some(existing) = &before {
        if !access_visible(access.as_ref(), existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
    }
    let requested_tenant = dept
        .tenant_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| before.as_ref().and_then(|row| row.tenant_id.clone()));
    let target_tenant = if scope.required {
        resolve_write_tenant(&user, &scope, requested_tenant.as_deref())?
    } else {
        before.as_ref().and_then(|row| row.tenant_id.clone())
    };
    if let (Some(existing), Some(target)) = (
        before.as_ref().and_then(|row| row.tenant_id.as_deref()),
        target_tenant.as_deref(),
    ) {
        if existing != target {
            return Err(WebError::BadRequest("dept.tenant_immutable".into()));
        }
    }
    if let Some(tenant) = &target_tenant {
        match catalog
            .get_tenant(tenant.clone())
            .await
            .map_err(WebError::Internal)?
        {
            Some(record) if record.status == crate::catalog::TenantStatus::Disabled => {
                return Err(WebError::Forbidden("tenant_disabled".into()));
            }
            Some(_) => {}
            None => catalog
                .ensure_tenant(tenant.clone())
                .await
                .map_err(WebError::Internal)?,
        }
    }
    dept.tenant_id = target_tenant;
    // Only a *changed* parent link is validated — the same rule as a user's
    // `dept_id`: a form re-sends the stored value on every edit, so a stored
    // parent (a row predating required mode) would otherwise freeze
    // the department against renames and re-sorts.
    let next_parent = dept.parent_id.take().filter(|p| !p.trim().is_empty());
    let parent_unchanged = before.as_ref().is_some_and(|existing| {
        existing
            .parent_id
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            == next_parent.as_deref()
    });
    if !parent_unchanged {
        validate_dept_parent(
            &scope,
            dept.tenant_id.as_deref(),
            &*catalog,
            next_parent.as_deref(),
        )
        .await?;
    }
    dept.parent_id = next_parent;
    catalog
        .save_dept(dept.clone())
        .await
        .map_err(WebError::Internal)?;
    refresh_dept_scopes(&*catalog, &*users).await?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.depts",
        Some(&dept.id),
        if before.is_some() { "update" } else { "create" },
        before.and_then(|o| serde_json::to_value(o).ok()),
        serde_json::to_value(&dept).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": dept })))
}

pub(super) async fn delete_dept(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.delete")?;
    let access = actor_access(&user, &scope)?;
    let before = catalog
        .get_dept(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let Some(before) = before else {
        return Err(WebError::NotFound);
    };
    if !access_visible(access.as_ref(), before.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    // Capture the roles whose custom scope names this department: the delete
    // strips the id, and their holders must be re-materialized so no session
    // keeps a scope pointing at a row that no longer exists.
    let affected = catalog
        .remove_dept_from_roles(id.clone())
        .await
        .map_err(WebError::Internal)?;
    catalog
        .delete_dept(id.clone())
        .await
        .map_err(WebError::Internal)?;
    for role_id in &affected {
        resync_role_holders(&*catalog, &*users, &*inv, role_id)
            .await
            .map_err(WebError::Internal)?;
    }
    refresh_dept_scopes(&*catalog, &*users).await?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.depts",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// A department may only hang under an **existing** parent of its own tenant:
/// the parent link is what the subtree (and therefore every holder's data scope)
/// is resolved from, so a dangling or foreign parent would silently detach a
/// department from its tenant's tree.
///
/// Off mode has no tenants to compare, so only existence is enforced there.
async fn validate_dept_parent(
    scope: &crate::tenant::TenantScope,
    tenant: Option<&str>,
    catalog: &dyn crate::catalog::CatalogStore,
    parent_id: Option<&str>,
) -> Result<(), WebError> {
    let Some(parent_id) = parent_id.filter(|p| !p.trim().is_empty()) else {
        return Ok(());
    };
    let parent = catalog
        .get_dept(parent_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    match parent {
        Some(parent) if !scope.required || parent.tenant_id.as_deref() == tenant => Ok(()),
        _ => Err(WebError::BadRequest(DEPT_PARENT_INVALID.into())),
    }
}

/// Keep the denormalized `dept_scope` attr in sync after tree changes.
async fn refresh_dept_scopes(
    catalog: &dyn crate::catalog::CatalogStore,
    users: &dyn forge_auth::UserDirectory,
) -> Result<(), WebError> {
    use crate::dept_scope::{encode, subtree_ids, DEPT_SCOPE_ATTR};
    let depts = catalog.list_depts().await.map_err(WebError::Internal)?;
    let extras = catalog
        .list_user_extras()
        .await
        .map_err(WebError::Internal)?;
    for (user_id, extra) in extras {
        let scope = extra
            .dept_id
            .as_deref()
            .map(|dept| encode(&subtree_ids(&depts, dept)))
            .unwrap_or_default();
        let Some(mut account) = users.find_by_id(&user_id).await.map_err(WebError::from)? else {
            continue;
        };
        if account.attrs.get(DEPT_SCOPE_ATTR).unwrap_or("") == scope {
            continue;
        }
        if scope.is_empty() {
            account.attrs.remove(DEPT_SCOPE_ATTR);
        } else {
            account.attrs.insert(DEPT_SCOPE_ATTR, scope);
        }
        users.save(account).await.map_err(WebError::from)?;
    }
    Ok(())
}

//    dicts
pub(super) async fn list_dict_types(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let types = catalog
        .list_dict_types()
        .await
        .map_err(WebError::Internal)?;
    let (data, total) = page_records(types, &params)?;
    Ok(Json(json!({
        "data": data,
        "total": total,
        "config_revision": catalog.config_revision(),
    })))
}

pub(super) async fn save_dict_type(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    row.code = row.code.trim().to_string();
    row.name = row.name.trim().to_string();
    crate::validate_dict_type(&row).map_err(WebError::BadRequest)?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_dict_type(row.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.dict_types",
        Some(&row.id),
        "save",
        None,
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": row })))
}

pub(super) async fn delete_dict_type(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
    catalog
        .delete_dict_type(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.dict_types",
        Some(&id),
        "delete",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn list_dict_items(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let items = catalog
        .list_dict_items(params.get("type_code").map(|s| s.to_string()))
        .await
        .map_err(WebError::Internal)?;
    let (data, total) = page_records(items, &params)?;
    Ok(Json(json!({
        "data": data,
        "total": total,
        "config_revision": catalog.config_revision(),
    })))
}

pub(super) async fn save_dict_item(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    row.type_code = row.type_code.trim().to_string();
    row.label = row.label.trim().to_string();
    row.value = row.value.trim().to_string();
    crate::validate_dict_item(&row).map_err(WebError::BadRequest)?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_dict_item(row.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.dict_items",
        Some(&row.id),
        "save",
        None,
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": row })))
}

pub(super) async fn delete_dict_item(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
    catalog
        .delete_dict_item(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.dict_items",
        Some(&id),
        "delete",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

//    params
pub(super) async fn list_params(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.access")?;
    let params_rows = catalog.list_params().await.map_err(WebError::Internal)?;
    let (data, total) = page_records(params_rows, &params)?;
    Ok(Json(json!({
        "data": data,
        "total": total,
        "config_revision": catalog.config_revision(),
    })))
}

pub(super) async fn save_param(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<ParamRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.update")?;
    row.key = row.key.trim().to_string();
    crate::validate_param(&row).map_err(WebError::BadRequest)?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_param(row.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.params",
        Some(&row.id),
        "save",
        None,
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": row })))
}

pub(super) async fn delete_param(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.delete")?;
    catalog
        .delete_param(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.params",
        Some(&id),
        "delete",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

//    PUT wrappers (path id overrides body id)
pub(super) async fn save_role_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    require_platform_admin(&user, &scope)?;
    // PUT only updates: authorization runs first, so an unauthorized caller
    // cannot probe which ids exist.
    let before = catalog
        .get_role(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if before.builtin {
        return Err(WebError::Forbidden("builtin_role_immutable".into()));
    }
    role.id = id;
    role.builtin = false;
    role.created_at = before.created_at;
    role.updated_at = forge_auth::unix_now();
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    validate_role_grants(
        &user.user.permissions,
        published.as_slice(),
        &menus,
        &role.menu_ids,
    )
    .map_err(WebError::Forbidden)?;
    validate_role_scope(&user, &role, &*catalog).await?;
    catalog
        .save_role(role.clone())
        .await
        .map_err(WebError::Internal)?;
    // Anything that feeds materialized authorization must reach the holders.
    if before.status != role.status
        || before.menu_ids != role.menu_ids
        || before.data_scope != role.data_scope
        || before.dept_ids != role.dept_ids
    {
        resync_role_holders(&*catalog, &*users, &*inv, &role.id)
            .await
            .map_err(WebError::Internal)?;
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.roles",
        Some(&role.id),
        "update",
        serde_json::to_value(&before).ok(),
        serde_json::to_value(&role).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": role })))
}

pub(super) async fn save_dept_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    dept.id = id;
    save_dept(
        user,
        State(catalog),
        State(users),
        State(scope),
        State(audit),
        Json(dept),
    )
    .await
}

pub(super) async fn save_dict_type_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_type(user, State(catalog), State(audit), Json(row)).await
}

pub(super) async fn save_dict_item_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_item(user, State(catalog), State(audit), Json(row)).await
}

pub(super) async fn save_param_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<ParamRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_param(user, State(catalog), State(audit), Json(row)).await
}

#[cfg(test)]
mod role_route_tests {
    use super::*;
    use crate::catalog::{MemoryCatalog, MenuRecord, UserProfileExtra};
    use crate::tenant::{SharedTenantScope, TenantScope};
    use axum::extract::State;
    use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
    use forge_auth::{CurrentUser, MemoryUserDirectory, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity, NoopSessionInvalidation};
    use std::sync::Arc;

    fn account(id: &str, permissions: &[&str]) -> UserAccount {
        UserAccount {
            id: id.into(),
            username: id.into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: permissions.iter().map(|p| (*p).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        }
    }

    fn actor(id: &str, permissions: &[&str], data_scope: Option<&str>) -> CurrentUser {
        let mut attrs = AttrMap::new();
        if let Some(scope) = data_scope {
            attrs.insert(crate::SCOPE_ATTR, scope);
        }
        let mut user = account(id, permissions);
        user.attrs = attrs.clone();
        CurrentUser {
            session_id: "s1".into(),
            user,
            identity: Identity {
                user_id: Some(id.into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
        }
    }

    fn admin() -> CurrentUser {
        actor("admin", &["*"], Some("all"))
    }

    fn scope() -> SharedTenantScope {
        Arc::new(TenantScope { required: false })
    }

    fn published() -> SharedPermissionCodes {
        Arc::new(vec![
            "orders.access".to_string(),
            "orders.create".to_string(),
            "orders.read".to_string(),
        ])
    }

    fn audit() -> SharedAudit {
        MemoryAuditLog::shared() as SharedAudit
    }

    fn users() -> SharedUsers {
        Arc::new(MemoryUserDirectory::new())
    }

    fn inv() -> SharedInvalidation {
        Arc::new(NoopSessionInvalidation)
    }

    /// `SessionInvalidation` double that counts revocations, so a test can tell
    /// "no holder was touched" from "a holder was re-materialized unchanged".
    #[derive(Default)]
    struct CountingInv {
        revokes: std::sync::atomic::AtomicUsize,
    }

    impl CountingInv {
        fn revokes(&self) -> usize {
            self.revokes.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl forge_kernel::core::SessionInvalidation for CountingInv {
        fn revoke_user_sessions<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>
        {
            Box::pin(async move {
                self.revokes
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            })
        }

        fn bump_perm_version<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, String>> + Send + 'a>>
        {
            Box::pin(async { Ok(0) })
        }
    }

    fn menu(id: &str, permission: Option<&str>) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            title: id.into(),
            menu_type: "menu".into(),
            permission: permission.map(str::to_string),
            ..Default::default()
        }
    }

    async fn errors<T>(result: Result<T, WebError>) -> String {
        format!("{:?}", result.err().expect("expected an error"))
    }

    /// POST rejects a client-supplied id: role ids are server-owned (a client id
    /// could overwrite an existing role).
    #[tokio::test]
    async fn create_rejects_client_id() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = save_role(
            admin(),
            State(catalog),
            State(published()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                id: "client".into(),
                name: "x".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("client_id_forbidden"));
    }

    /// A custom scope travels with its department set and is stored as sent.
    #[tokio::test]
    async fn console_payload_carries_custom_departments() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_dept(DeptRecord {
                id: "d1".into(),
                parent_id: None,
                name: "HQ".into(),
                sort: 0,
                status: "active".into(),
                tenant_id: None,
            })
            .await
            .unwrap();
        let payload = json!({
            "name": "ops",
            "remark": "custom scope",
            "status": "active",
            "sort": 0,
            "data_scope": "custom",
            "menu_ids": [],
            "dept_ids": ["d1"],
        });
        let role: RoleRecord =
            serde_json::from_value(payload).expect("console payload must deserialize");
        let out = save_role(
            admin(),
            State(catalog.clone()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(role),
        )
        .await
        .unwrap();
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog.get_role(id).await.unwrap().expect("stored");
        assert_eq!(stored.data_scope, DataScope::Custom);
        assert_eq!(stored.dept_ids, vec!["d1".to_string()]);
    }

    /// The exact JSON the role console sends (`RESOURCE_BEHAVIORS["system.roles"]
    /// .toBody`): no `id`, no `permissions`, and the v2 scope/status/sort fields.
    #[tokio::test]
    async fn console_payload_round_trips_scope_status_and_sort() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(MenuRecord {
                id: "orders".into(),
                title: "Orders".into(),
                menu_type: "menu".into(),
                permission: Some("orders.access".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let payload = json!({
            "name": "ops",
            "remark": null,
            "status": "disabled",
            "sort": 7,
            "data_scope": "dept",
            "menu_ids": ["orders"],
        });
        let role: RoleRecord =
            serde_json::from_value(payload).expect("console payload must deserialize");
        let out = save_role(
            admin(),
            State(catalog.clone()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(role),
        )
        .await
        .unwrap();
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog.get_role(id).await.unwrap().expect("stored");
        assert_eq!(stored.name, "ops");
        assert_eq!(stored.status, RoleStatus::Disabled);
        assert_eq!(stored.sort, 7);
        assert_eq!(stored.data_scope, DataScope::Dept);
        assert_eq!(stored.menu_ids, vec!["orders".to_string()]);
    }

    /// The department console payload (`DeptRecord` on the wire): `status` and
    /// `sort` are sent explicitly, so create/update must deserialize as-is.
    #[tokio::test]
    async fn dept_console_payload_round_trips_status() {
        let row: crate::catalog::DeptRecord = serde_json::from_value(json!({
            "parent_id": null,
            "name": "HQ",
            "sort": 2,
            "status": "disabled",
        }))
        .expect("dept console payload must deserialize");
        assert_eq!(row.name, "HQ");
        assert_eq!(row.sort, 2);
        assert_eq!(row.status, "disabled");
        assert!(row.id.is_empty());
        assert_eq!(row.tenant_id, None);
    }

    /// A created role gets a server id and derives everything from menu nodes.
    #[tokio::test]
    async fn create_derives_permissions_from_nodes() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(MenuRecord {
                id: "orders.create".into(),
                title: "Create".into(),
                menu_type: "button".into(),
                parent_id: Some("orders".into()),
                permission: Some("orders.create".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let out = save_role(
            admin(),
            State(catalog),
            State(published()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "ops".into(),
                menu_ids: vec!["orders.create".into()],
                data_scope: DataScope::SelfOnly,
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        let body = out.0;
        assert!(body["data"]["id"].as_str().unwrap().len() > 10);
        assert_eq!(body["data"]["menu_ids"], json!(["orders.create"]));
    }

    /// POST `{"builtin": true}` must not persist a builtin role (builtin resolves
    /// to `["*"]`, so accepting it would be privilege escalation).
    #[tokio::test]
    async fn post_with_builtin_true_persists_non_builtin_role() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let out = save_role(
            admin(),
            State(catalog.clone()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "auditor".into(),
                builtin: true,
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog.get_role(id).await.unwrap().expect("stored");
        assert!(!stored.builtin);
        assert!(stored.created_at > 0);
        assert_eq!(stored.created_at, stored.updated_at);
    }

    #[tokio::test]
    async fn create_rejects_scope_escalation() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_role(
                actor("ops", &["system.role.update"], Some("dept")),
                State(catalog),
                State(published()),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    name: "all-seeing".into(),
                    data_scope: DataScope::All,
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("scope_escalation"), "{err}");
    }

    #[tokio::test]
    async fn create_rejects_custom_scope_without_depts() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_role(
                admin(),
                State(catalog),
                State(published()),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    name: "custom".into(),
                    data_scope: DataScope::Custom,
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("role.scope_depts.required"), "{err}");
    }

    #[tokio::test]
    async fn create_rejects_unknown_depts() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_role(
                admin(),
                State(catalog),
                State(published()),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    name: "custom".into(),
                    data_scope: DataScope::Custom,
                    dept_ids: vec!["ghost".into()],
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("role.scope_depts.unknown"), "{err}");
    }

    /// PUT of an unknown id is a 404, never an implicit create.
    #[tokio::test]
    async fn put_unknown_role_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_role_put(
                admin(),
                Path("ghost".into()),
                State(catalog),
                State(users()),
                State(inv()),
                State(published()),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    name: "ghost".into(),
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("NotFound"), "{err}");
    }

    /// Authorization runs before the existence lookup: a caller who may not
    /// write roles learns nothing about which ids exist.
    #[tokio::test]
    async fn put_checks_permission_before_lookup() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_role_put(
                actor("reader", &["audit.read"], None),
                Path("ghost".into()),
                State(catalog),
                State(users()),
                State(inv()),
                State(published()),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    name: "ghost".into(),
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("missing permission"), "{err}");
    }

    #[tokio::test]
    async fn put_rejects_builtin_role() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_role(RoleRecord {
                id: "role-admin".into(),
                name: "Administrator".into(),
                builtin: true,
                ..Default::default()
            })
            .await
            .unwrap();
        let err = errors(
            save_role_put(
                admin(),
                Path("role-admin".into()),
                State(catalog.clone()),
                State(users()),
                State(inv()),
                State(published()),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    name: "hijacked".into(),
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("builtin_role_immutable"), "{err}");
        let stored = catalog
            .get_role("role-admin".into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.name, "Administrator");
    }

    /// `builtin` and `created_at` are server-owned on update too; the body may
    /// try to grant them but the stored semantics win.
    #[tokio::test]
    async fn put_forces_non_builtin_and_preserves_created_at() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_role(RoleRecord {
                id: "r1".into(),
                name: "ops".into(),
                created_at: 111,
                updated_at: 111,
                ..Default::default()
            })
            .await
            .unwrap();
        let out = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                id: "other".into(),
                name: "ops-renamed".into(),
                builtin: true,
                created_at: 999,
                updated_at: 999,
                menu_ids: vec![],
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["id"], "r1");
        let stored = catalog.get_role("r1".into()).await.unwrap().unwrap();
        assert!(!stored.builtin);
        assert_eq!(stored.created_at, 111);
        assert_eq!(stored.name, "ops-renamed");
        assert!(stored.updated_at > 111);
        assert!(catalog.get_role("other".into()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn delete_rejects_builtin_role() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_role(RoleRecord {
                id: "role-admin".into(),
                name: "Administrator".into(),
                builtin: true,
                ..Default::default()
            })
            .await
            .unwrap();
        let err = errors(
            delete_role(
                admin(),
                Path("role-admin".into()),
                State(catalog.clone()),
                State(users()),
                State(inv()),
                State(scope()),
                State(audit()),
            )
            .await,
        )
        .await;
        assert!(err.contains("builtin_role_immutable"), "{err}");
        assert!(catalog
            .get_role("role-admin".into())
            .await
            .unwrap()
            .is_some());
    }

    /// Deleting a role strips it from holders, re-materializes their
    /// authorization (empty) and never leaves a dangling assignment.
    #[tokio::test]
    async fn delete_role_strips_holder_assignment() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .set_user_extra(
                "u1".into(),
                UserProfileExtra {
                    role_ids: vec!["r1".into()],
                    dept_id: None,
                },
            )
            .await
            .unwrap();

        let _ = delete_role(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap();

        assert!(catalog.get_role("r1".into()).await.unwrap().is_none());
        assert!(catalog
            .get_user_extra("u1".into())
            .await
            .unwrap()
            .role_ids
            .is_empty());
        let saved = users.find_by_id("u1").await.unwrap().unwrap();
        assert!(saved.permissions.is_empty());
        assert_eq!(saved.perm_version, 2);
    }

    /// DELETE of an unknown id is a 404 (no silent success).
    #[tokio::test]
    async fn delete_unknown_role_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            delete_role(
                admin(),
                Path("ghost".into()),
                State(catalog),
                State(users()),
                State(inv()),
                State(scope()),
                State(audit()),
            )
            .await,
        )
        .await;
        assert!(err.contains("NotFound"), "{err}");
    }

    /// A PUT that changes anything feeding materialized authorization
    /// (`menu_ids` / `status` / `data_scope` / `dept_ids`) reaches the holder:
    /// permissions, scope attrs and `perm_version` all move.
    #[tokio::test]
    async fn put_resyncs_holder_authorization() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        let inv = Arc::new(CountingInv::default());
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_menu(menu("orders.create", Some("orders.create")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .set_user_extra(
                "u1".into(),
                UserProfileExtra {
                    role_ids: vec!["r1".into()],
                    dept_id: None,
                },
            )
            .await
            .unwrap();

        let _ = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv.clone() as SharedInvalidation),
            State(published()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "ops".into(),
                menu_ids: vec!["orders".into(), "orders.create".into()],
                data_scope: DataScope::Dept,
                ..Default::default()
            }),
        )
        .await
        .unwrap();

        let saved = users.find_by_id("u1").await.unwrap().unwrap();
        assert_eq!(
            saved.permissions,
            vec!["orders.access".to_string(), "orders.create".to_string()]
        );
        assert_eq!(saved.attrs.get(crate::SCOPE_ATTR), Some("dept"));
        assert_eq!(saved.perm_version, 2);
        assert_eq!(inv.revokes(), 1);
    }

    /// A cosmetic PUT (name / remark / sort) changes no authorization input, so
    /// the holder keeps its session: no `perm_version` bump, no revocation.
    #[tokio::test]
    async fn put_cosmetic_edit_does_not_touch_holders() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        let inv = Arc::new(CountingInv::default());
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        let mut holder = account("u1", &["orders.access"]);
        holder.attrs.insert(crate::SCOPE_ATTR, "self");
        users.save(holder).await.unwrap();
        catalog
            .set_user_extra(
                "u1".into(),
                UserProfileExtra {
                    role_ids: vec!["r1".into()],
                    dept_id: None,
                },
            )
            .await
            .unwrap();

        let _ = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv.clone() as SharedInvalidation),
            State(published()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "ops-renamed".into(),
                remark: Some("cosmetic".into()),
                sort: 7,
                menu_ids: vec!["orders".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap();

        let saved = users.find_by_id("u1").await.unwrap().unwrap();
        assert_eq!(saved.permissions, vec!["orders.access".to_string()]);
        assert_eq!(saved.attrs.get(crate::SCOPE_ATTR), Some("self"));
        assert_eq!(saved.perm_version, 1);
        assert_eq!(inv.revokes(), 0);
        assert_eq!(
            catalog.get_role("r1".into()).await.unwrap().unwrap().name,
            "ops-renamed"
        );
    }

    /// Role lists page in a stable `(sort, created_at, id)` order.
    #[tokio::test]
    async fn list_roles_pages_in_stable_order() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for (id, sort) in [("b", 2), ("c", 1), ("a", 1)] {
            catalog
                .save_role(RoleRecord {
                    id: id.into(),
                    name: id.into(),
                    sort,
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        let out = list_roles(
            admin(),
            State(catalog),
            Query(BTreeMap::<String, String>::new()),
        )
        .await
        .unwrap();
        let ids: Vec<String> = out.0["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids, vec!["a", "c", "b"]);
    }

    /// Disabled roles contribute nothing to the navigation tree.
    #[tokio::test]
    async fn menus_tree_counts_only_active_roles() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_menu(menu("dashboard", None)).await.unwrap();
        catalog
            .save_role(RoleRecord {
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["dashboard".into()],
                status: RoleStatus::Disabled,
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .set_user_extra(
                "u1".into(),
                UserProfileExtra {
                    role_ids: vec!["r1".into()],
                    dept_id: None,
                },
            )
            .await
            .unwrap();
        let out = menus_tree(actor("u1", &[], None), State(catalog))
            .await
            .unwrap();
        assert_eq!(out.0["data"].as_array().unwrap().len(), 0);
    }

    /// Wildcard navigation comes from a **held** active builtin role — the mere
    /// existence of one elsewhere must not widen another user's tree.
    #[tokio::test]
    async fn menus_tree_wildcard_requires_a_held_builtin_role() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_menu(menu("dashboard", None)).await.unwrap();
        catalog
            .save_role(RoleRecord {
                id: "role-admin".into(),
                name: "Administrator".into(),
                builtin: true,
                ..Default::default()
            })
            .await
            .unwrap();

        let outsider = menus_tree(actor("u1", &[], None), State(catalog.clone()))
            .await
            .unwrap();
        assert_eq!(outsider.0["data"].as_array().unwrap().len(), 0);

        catalog
            .set_user_extra(
                "u1".into(),
                UserProfileExtra {
                    role_ids: vec!["role-admin".into()],
                    dept_id: None,
                },
            )
            .await
            .unwrap();
        let holder = menus_tree(actor("u1", &[], None), State(catalog))
            .await
            .unwrap();
        let rows = holder.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "dashboard");
    }

    /// The permission tree is the full menu forest, buttons included, so the
    /// role editor can grant node-level permissions.
    #[tokio::test]
    async fn permission_tree_includes_buttons() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(MenuRecord {
                id: "orders".into(),
                title: "Orders".into(),
                menu_type: "dir".into(),
                sort: 1,
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "orders.list".into(),
                title: "Orders".into(),
                menu_type: "menu".into(),
                parent_id: Some("orders".into()),
                permission: Some("orders.access".into()),
                sort: 1,
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "orders.create".into(),
                title: "Create".into(),
                menu_type: "button".into(),
                parent_id: Some("orders.list".into()),
                permission: Some("orders.create".into()),
                sort: 1,
                ..Default::default()
            })
            .await
            .unwrap();

        let out = permission_tree(admin(), State(catalog)).await.unwrap();
        let root = &out.0["data"][0];
        assert_eq!(root["id"], "orders");
        assert_eq!(root["children"][0]["id"], "orders.list");
        assert_eq!(root["children"][0]["children"][0]["id"], "orders.create");
        assert_eq!(root["children"][0]["children"][0]["menu_type"], "button");
    }

    #[tokio::test]
    async fn permission_tree_requires_role_access() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(permission_tree(actor("u1", &[], None), State(catalog)).await).await;
        assert!(err.contains("missing permission"), "{err}");
    }

    /// A permission change on a node re-materializes every holder.
    #[tokio::test]
    async fn menu_permission_change_resyncs_holders() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .set_user_extra(
                "u1".into(),
                UserProfileExtra {
                    role_ids: vec!["r1".into()],
                    dept_id: None,
                },
            )
            .await
            .unwrap();

        let _ = save_menu_put(
            admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(MenuWrite {
                parent_id: None,
                title: "Orders".into(),
                menu_type: "menu".into(),
                path: Some("/orders".into()),
                component_key: Some("orders".into()),
                permission: Some("orders.read".into()),
                ..default_write()
            }),
        )
        .await
        .unwrap();

        assert_eq!(
            users.find_by_id("u1").await.unwrap().unwrap().permissions,
            vec!["orders.read".to_string()]
        );
    }

    /// A node may only publish a code from the catalog: anything else (including
    /// `*`) would be materialized for every holder, bypassing role validation.
    #[tokio::test]
    async fn create_rejects_foreign_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for (code, expected) in [
            (
                "system.user.delete",
                "menu.permission.unknown:system.user.delete",
            ),
            ("*", "menu.permission.invalid"),
        ] {
            let err = errors(
                save_menu(
                    admin(),
                    State(catalog.clone()),
                    State(published()),
                    State(scope()),
                    State(audit()),
                    Json(MenuWrite {
                        title: "Users".into(),
                        menu_type: "menu".into(),
                        path: Some("/users".into()),
                        component_key: Some("users".into()),
                        permission: Some(code.into()),
                        ..default_write()
                    }),
                )
                .await,
            )
            .await;
            assert!(err.contains(expected), "{code}: {err}");
        }
        assert!(catalog.list_menus().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn create_accepts_published_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let out = save_menu(
            admin(),
            State(catalog.clone()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(MenuWrite {
                title: "Orders".into(),
                menu_type: "menu".into(),
                path: Some("/orders".into()),
                component_key: Some("orders".into()),
                permission: Some("orders.access".into()),
                ..default_write()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["permission"], "orders.access");
    }

    /// The same rule on update, and a rejected write never persists.
    #[tokio::test]
    async fn put_rejects_foreign_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        for (code, expected) in [
            (
                "system.user.delete",
                "menu.permission.unknown:system.user.delete",
            ),
            ("*", "menu.permission.invalid"),
        ] {
            let err = errors(
                save_menu_put(
                    admin(),
                    Path("orders".into()),
                    State(catalog.clone()),
                    State(users.clone()),
                    State(inv()),
                    State(published()),
                    State(scope()),
                    State(audit()),
                    Json(MenuWrite {
                        title: "Orders".into(),
                        menu_type: "menu".into(),
                        path: Some("/orders".into()),
                        component_key: Some("orders".into()),
                        permission: Some(code.into()),
                        ..default_write()
                    }),
                )
                .await,
            )
            .await;
            assert!(err.contains(expected), "{code}: {err}");
        }
        let stored = catalog.list_menus().await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].permission.as_deref(), Some("orders.access"));
    }

    #[tokio::test]
    async fn put_accepts_published_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        let out = save_menu_put(
            admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(users),
            State(inv()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(MenuWrite {
                title: "Orders".into(),
                menu_type: "menu".into(),
                path: Some("/orders".into()),
                component_key: Some("orders".into()),
                permission: Some("orders.read".into()),
                ..default_write()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["permission"], "orders.read");
    }

    /// Directories still carry no permission code at all.
    #[tokio::test]
    async fn dir_still_rejects_any_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_menu(
                admin(),
                State(catalog),
                State(published()),
                State(scope()),
                State(audit()),
                Json(MenuWrite {
                    title: "System".into(),
                    menu_type: "dir".into(),
                    permission: Some("orders.access".into()),
                    ..default_write()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("menu.dir.permission_forbidden"), "{err}");
    }

    /// Deleting a node re-materializes the roles that carried it.
    #[tokio::test]
    async fn delete_menu_resyncs_carrying_roles() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .set_user_extra(
                "u1".into(),
                UserProfileExtra {
                    role_ids: vec!["r1".into()],
                    dept_id: None,
                },
            )
            .await
            .unwrap();

        let _ = delete_menu(
            admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap();

        let role = catalog.get_role("r1".into()).await.unwrap().unwrap();
        assert!(role.menu_ids.is_empty());
        assert!(users
            .find_by_id("u1")
            .await
            .unwrap()
            .unwrap()
            .permissions
            .is_empty());
    }

    fn required_scope() -> SharedTenantScope {
        Arc::new(TenantScope { required: true })
    }

    fn tenant_actor(id: &str, permissions: &[&str], tenant: &str) -> CurrentUser {
        let mut user = account(id, permissions);
        user.attrs.insert("tenant", tenant);
        let attrs = user.attrs.clone();
        CurrentUser {
            session_id: "s1".into(),
            user,
            identity: Identity {
                user_id: Some(id.into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
        }
    }

    fn dept(id: &str, tenant: Option<&str>) -> DeptRecord {
        DeptRecord {
            id: id.into(),
            parent_id: None,
            name: id.into(),
            sort: 0,
            status: "active".into(),
            tenant_id: tenant.map(str::to_string),
        }
    }

    fn empty_params() -> BTreeMap<String, String> {
        BTreeMap::new()
    }

    #[tokio::test]
    async fn required_mode_lists_only_the_actor_tenant_depts() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for row in [
            dept("d-a", Some("a")),
            dept("d-b", Some("b")),
            dept("d-none", None),
        ] {
            catalog.save_dept(row).await.unwrap();
        }
        let out = list_depts(
            tenant_actor("ops", &["system.dept.access"], "a"),
            State(catalog.clone()),
            State(required_scope()),
            Query(empty_params()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(1));
        assert_eq!(out.0["data"][0]["id"], json!("d-a"));

        // Off mode keeps the single-tenant view intact.
        let out = list_depts(
            actor("ops", &["system.dept.access"], None),
            State(catalog.clone()),
            State(scope()),
            Query(empty_params()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(3));
    }

    /// The tenant is server-owned: it is stamped from the actor, and a foreign
    /// payload tenant is an isolation attempt.
    #[tokio::test]
    async fn required_mode_save_dept_stamps_or_rejects_the_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let out = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(dept("d-new", None)),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["tenant_id"], json!("a"));
        let stored = catalog.get_dept("d-new".into()).await.unwrap().unwrap();
        assert_eq!(stored.tenant_id.as_deref(), Some("a"));

        let err = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(dept("d-other", Some("b"))),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant_mismatch"), "{err:?}");
    }

    /// The parent link is what the subtree (and every holder's data scope) is
    /// resolved from: a department may not be hung under a foreign or a missing
    /// parent.
    #[tokio::test]
    async fn required_mode_rejects_a_foreign_or_missing_parent_dept() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-a", Some("a"))).await.unwrap();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        for parent in ["d-b", "d-ghost"] {
            let mut row = dept("d-new", None);
            row.parent_id = Some(parent.into());
            let err = save_dept(
                tenant_actor("ops", &["system.dept.update"], "a"),
                State(catalog.clone()),
                State(users()),
                State(required_scope()),
                State(audit()),
                Json(row),
            )
            .await
            .unwrap_err();
            assert!(
                format!("{err:?}").contains("dept.parent.invalid"),
                "{parent}: {err:?}"
            );
            assert!(catalog.get_dept("d-new".into()).await.unwrap().is_none());
        }

        // A parent of the actor's own tenant is accepted.
        let mut row = dept("d-child", None);
        row.parent_id = Some("d-a".into());
        let out = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(row),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["parent_id"], json!("d-a"));
    }

    /// Same tolerance as a user's `dept_id`: an unchanged stored parent (a row
    /// from before the required-mode flip) must not freeze its department, while
    /// re-pointing it at another tenant's department is still refused.
    #[tokio::test]
    async fn required_mode_stored_parent_does_not_block_edits() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-stored", None)).await.unwrap();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        let mut child = dept("d-child", Some("a"));
        child.parent_id = Some("d-stored".into());
        catalog.save_dept(child).await.unwrap();

        let mut edit = dept("d-child", Some("a"));
        edit.parent_id = Some("d-stored".into());
        edit.name = "renamed".into();
        let out = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(edit),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["name"], json!("renamed"));

        let mut moved = dept("d-child", Some("a"));
        moved.parent_id = Some("d-b".into());
        let err = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(moved),
        )
        .await
        .unwrap_err();
        assert!(
            format!("{err:?}").contains("dept.parent.invalid"),
            "{err:?}"
        );
        assert_eq!(
            catalog
                .get_dept("d-child".into())
                .await
                .unwrap()
                .unwrap()
                .parent_id
                .as_deref(),
            Some("d-stored")
        );
    }

    /// Off mode has no tenants to compare, but a dangling parent still detaches
    /// the department from the tree, so existence is enforced there too.
    #[tokio::test]
    async fn off_mode_requires_an_existing_parent_dept() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let mut row = dept("d-new", None);
        row.parent_id = Some("d-ghost".into());
        let err = save_dept(
            admin(),
            State(catalog.clone()),
            State(users()),
            State(scope()),
            State(audit()),
            Json(row),
        )
        .await
        .unwrap_err();
        assert!(
            format!("{err:?}").contains("dept.parent.invalid"),
            "{err:?}"
        );
        assert!(catalog.get_dept("d-new".into()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn required_mode_cannot_overwrite_a_foreign_dept() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        let mut hijack = dept("d-b", Some("b"));
        hijack.name = "hijacked".into();
        let err = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(hijack),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert_eq!(
            catalog.get_dept("d-b".into()).await.unwrap().unwrap().name,
            "d-b"
        );
    }

    #[tokio::test]
    async fn required_mode_delete_dept_cross_tenant_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        let err = delete_dept(
            tenant_actor("ops", &["system.dept.delete"], "a"),
            Path("d-b".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(required_scope()),
            State(audit()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert!(catalog.get_dept("d-b".into()).await.unwrap().is_some());
    }

    /// Off mode does not manage tenants, so an ordinary edit must not orphan an
    /// existing stamp (a later mode flip would hide the department).
    #[tokio::test]
    async fn off_mode_edit_preserves_the_existing_tenant_stamp() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        let mut edit = dept("d-b", None);
        edit.name = "renamed".into();
        let out = save_dept(
            admin(),
            State(catalog.clone()),
            State(users()),
            State(scope()),
            State(audit()),
            Json(edit),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["tenant_id"], json!("b"));
        assert_eq!(
            catalog
                .get_dept("d-b".into())
                .await
                .unwrap()
                .unwrap()
                .tenant_id
                .as_deref(),
            Some("b")
        );
    }

    /// Deleting a department also drops it from every role's custom scope and
    /// re-materializes the holders, so no session keeps a scope naming a row that
    /// no longer exists.
    #[tokio::test]
    async fn dept_delete_strips_role_scopes_and_resyncs_holders() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog.save_dept(dept("d1", None)).await.unwrap();
        catalog
            .save_role(RoleRecord {
                id: "r-custom".into(),
                name: "custom".into(),
                menu_ids: vec!["orders".into()],
                data_scope: DataScope::Custom,
                dept_ids: vec!["d1".into()],
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();
        let users = users();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .set_user_extra(
                "u1".into(),
                UserProfileExtra {
                    role_ids: vec!["r-custom".into()],
                    dept_id: None,
                },
            )
            .await
            .unwrap();
        let inv = Arc::new(CountingInv::default());

        let _ = delete_dept(
            admin(),
            Path("d1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv.clone()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap();

        let role = catalog.get_role("r-custom".into()).await.unwrap().unwrap();
        assert!(role.dept_ids.is_empty());
        let stored = users.find_by_id("u1").await.unwrap().unwrap();
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("custom"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), None);
        assert_eq!(inv.revokes(), 1);
    }

    /// Shared configuration (roles, menus) is visible to every tenant, so in
    /// required mode only a platform administrator may write it.
    #[tokio::test]
    async fn required_mode_reserves_shared_writes_to_platform_admins() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        let users = users();
        let write_menu = || MenuWrite {
            title: "Orders".into(),
            menu_type: "menu".into(),
            path: Some("/orders".into()),
            component_key: Some("orders".into()),
            ..default_write()
        };

        let saves = [
            errors(
                save_menu(
                    tenant_actor("ops", &["system.menu.update"], "a"),
                    State(catalog.clone()),
                    State(published()),
                    State(required_scope()),
                    State(audit()),
                    Json(write_menu()),
                )
                .await,
            )
            .await,
            errors(
                save_menu_put(
                    tenant_actor("ops", &["system.menu.update"], "a"),
                    Path("orders".into()),
                    State(catalog.clone()),
                    State(users.clone()),
                    State(inv()),
                    State(published()),
                    State(required_scope()),
                    State(audit()),
                    Json(write_menu()),
                )
                .await,
            )
            .await,
            errors(
                delete_menu(
                    tenant_actor("ops", &["system.menu.delete"], "a"),
                    Path("orders".into()),
                    State(catalog.clone()),
                    State(users.clone()),
                    State(inv()),
                    State(required_scope()),
                    State(audit()),
                )
                .await,
            )
            .await,
            errors(
                reorder_menus(
                    tenant_actor("ops", &["system.menu.update"], "a"),
                    State(catalog.clone()),
                    State(required_scope()),
                    State(audit()),
                    Json(ReorderMenus {
                        parent_id: None,
                        ordered_ids: vec!["orders".into()],
                    }),
                )
                .await,
            )
            .await,
            errors(
                save_role(
                    tenant_actor("ops", &["system.role.update"], "a"),
                    State(catalog.clone()),
                    State(published()),
                    State(required_scope()),
                    State(audit()),
                    Json(RoleRecord {
                        name: "ops".into(),
                        ..Default::default()
                    }),
                )
                .await,
            )
            .await,
        ];
        for err in saves {
            assert!(err.contains("platform_admin_required"), "{err}");
        }
        // The platform administrator (wildcard) may still write, and the write
        // lands in the shared catalog.
        let out = save_menu(
            tenant_actor("root", &["*"], "a"),
            State(catalog.clone()),
            State(published()),
            State(required_scope()),
            State(audit()),
            Json(write_menu()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["title"], json!("Orders"));
    }

    fn default_write() -> MenuWrite {
        MenuWrite {
            parent_id: None,
            title: String::new(),
            title_i18n: Default::default(),
            menu_type: "menu".into(),
            path: None,
            component_key: None,
            permission: None,
            icon: None,
            redirect: None,
            active_path: None,
            link_url: None,
            iframe: false,
            enabled: true,
            visible: true,
            keep_alive: true,
            fixed_tab: false,
            hide_tab: false,
            always_show: true,
            badge_dot: false,
            badge_text: None,
            query_params: Default::default(),
            description: None,
            sort: 0,
        }
    }
}
