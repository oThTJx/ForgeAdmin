//! System catalog routes: roles, menus, departments, dictionaries, parameters.

use super::{
    page_records, require_any_perm, require_perm, SharedCatalog, SharedInvalidation,
    SharedPermissionCodes, SharedUsers,
};
use crate::catalog::{
    DeptRecord, DictItemRecord, DictTypeRecord, MenuWrite, ParamRecord, RoleRecord,
};
use crate::menu_tree::authorized_menu_tree;
use crate::menu_validate::{validate_menu, validate_menu_delete};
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

//    roles
pub(super) async fn list_roles(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let roles = catalog.list_roles().await.map_err(WebError::Internal)?;
    let (data, total) = page_records(roles, &params);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn save_role(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(published): State<SharedPermissionCodes>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    crate::validate_role_permissions(
        &user.user.permissions,
        published.as_slice(),
        &role.permissions,
    )
    .map_err(WebError::Forbidden)?;
    if role.id.is_empty() {
        role.id = Uuid::new_v4().to_string();
    }
    let old = catalog
        .get_role(role.id.clone())
        .await
        .map_err(WebError::Internal)?;
    catalog
        .save_role(role.clone())
        .await
        .map_err(WebError::Internal)?;
    // Re-sync users that hold this role; bump perm_version.
    if old
        .as_ref()
        .map(|o| o.permissions != role.permissions)
        .unwrap_or(true)
    {
        for u in users.list().await.map_err(WebError::from)? {
            let extra = catalog
                .get_user_extra(u.id.clone())
                .await
                .map_err(WebError::Internal)?;
            if extra.role_ids.iter().any(|r| r == &role.id) {
                let mut account = u;
                account.permissions = catalog
                    .permissions_for_roles(extra.role_ids.clone())
                    .await
                    .map_err(WebError::Internal)?;
                let _ = inv.bump_perm_version(&account.id).await;
                if let Ok(Some(mut fresh)) = users.find_by_id(&account.id).await {
                    fresh.permissions = account.permissions;
                    let _ = users.save(fresh).await;
                }
                let _ = inv.revoke_user_sessions(&account.id).await;
            }
        }
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.roles",
        Some(&role.id),
        if old.is_some() { "update" } else { "create" },
        old.and_then(|o| serde_json::to_value(o).ok()),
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
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.delete")?;
    let before = catalog
        .get_role(id.clone())
        .await
        .map_err(WebError::Internal)?;
    // Strip role from holders and revoke sessions before deleting the row.
    for u in users.list().await.map_err(WebError::from)? {
        let mut extra = catalog
            .get_user_extra(u.id.clone())
            .await
            .map_err(WebError::Internal)?;
        if !extra.role_ids.iter().any(|r| r == &id) {
            continue;
        }
        extra.role_ids.retain(|r| r != &id);
        let mut account = u;
        account.permissions = catalog
            .permissions_for_roles(extra.role_ids.clone())
            .await
            .map_err(WebError::Internal)?;
        account.perm_version = account.perm_version.saturating_add(1);
        users.save(account.clone()).await.map_err(WebError::from)?;
        catalog
            .set_user_extra(account.id.clone(), extra)
            .await
            .map_err(WebError::Internal)?;
        let _ = inv.bump_perm_version(&account.id).await;
        let _ = inv.revoke_user_sessions(&account.id).await;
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
        before.and_then(|o| serde_json::to_value(o).ok()),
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
        .filter(|role| extra.role_ids.iter().any(|id| id == &role.id))
        .flat_map(|role| role.menu_ids.iter().cloned())
        .collect();
    let wildcard = permissions_grant(user.user.permissions.iter().map(String::as_str), "*");
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let tree = authorized_menu_tree(&user.user.permissions, &granted, wildcard, all);
    Ok(Json(json!({ "data": tree })))
}

pub(super) async fn save_menu(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(write): Json<MenuWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let id = Uuid::new_v4().to_string();
    let menu = write.into_record(id, None, true);
    validate_menu(&menu, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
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
    State(audit): State<SharedAudit>,
    Json(write): Json<MenuWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let before = all.iter().find(|m| m.id == id).cloned();
    let Some(existing) = before.clone() else {
        return Err(WebError::NotFound);
    };
    let menu = write.into_record(id.clone(), existing.owner_id.clone(), true);
    validate_menu(&menu, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    catalog
        .save_menu(menu.clone())
        .await
        .map_err(WebError::Internal)?;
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
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.delete")?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let Some(before) = all.iter().find(|m| m.id == id).cloned() else {
        return Err(WebError::NotFound);
    };
    validate_menu_delete(&before, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    catalog
        .delete_menu(id.clone())
        .await
        .map_err(WebError::Internal)?;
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
    State(audit): State<SharedAudit>,
    Json(body): Json<ReorderMenus>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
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
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.access")?;
    let depts = catalog.list_depts().await.map_err(WebError::Internal)?;
    let (data, total) = page_records(depts, &params);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn save_dept(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(audit): State<SharedAudit>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.update")?;
    if dept.id.is_empty() {
        dept.id = Uuid::new_v4().to_string();
    }
    let before = catalog
        .get_dept(dept.id.clone())
        .await
        .map_err(WebError::Internal)?;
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
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.delete")?;
    let before = catalog
        .get_dept(id.clone())
        .await
        .map_err(WebError::Internal)?;
    catalog
        .delete_dept(id.clone())
        .await
        .map_err(WebError::Internal)?;
    refresh_dept_scopes(&*catalog, &*users).await?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.depts",
        Some(&id),
        "delete",
        before.and_then(|o| serde_json::to_value(o).ok()),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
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
    let (data, total) = page_records(types, &params);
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
    let (data, total) = page_records(items, &params);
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
    let (data, total) = page_records(params_rows, &params);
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
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    role.id = id;
    save_role(
        user,
        State(catalog),
        State(users),
        State(inv),
        State(published),
        State(audit),
        Json(role),
    )
    .await
}

pub(super) async fn save_dept_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(audit): State<SharedAudit>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    dept.id = id;
    save_dept(user, State(catalog), State(users), State(audit), Json(dept)).await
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
