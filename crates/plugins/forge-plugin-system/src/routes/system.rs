//! System catalog routes: roles, menus, departments, dictionaries, parameters.

use super::{page_records, require_perm, SharedCatalog, SharedInvalidation, SharedUsers};
use crate::catalog::{
    DeptRecord, DictItemRecord, DictTypeRecord, MenuRecord, ParamRecord, RoleRecord,
};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_web::{Inject, Json, Path, Query, WebError};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

//    roles   
pub(super) async fn list_roles(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let roles = catalog.list_roles().await.map_err(WebError::Internal)?;
    let (data, total) = page_records(roles, &params);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn save_role(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(users): Inject<SharedUsers>,
    Inject(inv): Inject<SharedInvalidation>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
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
    Ok(Json(json!({ "data": role })))
}

pub(super) async fn delete_role(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.delete")?;
    catalog.delete_role(id).await.map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn list_permission_codes(
    user: CurrentUser,
    Inject(codes): Inject<Arc<Vec<String>>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    Ok(Json(json!({ "data": codes.as_slice() })))
}

//    menus   
pub(super) async fn list_menus_admin(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.access")?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    let (data, total) = page_records(menus, &params);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn menus_tree(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let allowed: Vec<_> = all
        .into_iter()
        .filter(|m| {
            if !m.visible {
                return false;
            }
            match &m.permission {
                None => true,
                Some(p) => {
                    permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), p)
                        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
                }
            }
        })
        .collect();
    Ok(Json(json!({ "data": build_tree(&allowed) })))
}

fn build_tree(menus: &[MenuRecord]) -> Vec<Value> {
    fn children_of(menus: &[MenuRecord], parent: Option<&str>) -> Vec<Value> {
        menus
            .iter()
            .filter(|m| m.parent_id.as_deref() == parent)
            .map(|m| {
                json!({
                    "id": m.id,
                    "parent_id": m.parent_id,
                    "title": m.title,
                    "title_i18n": m.title_i18n,
                    "path": m.path,
                    "component_key": m.component_key,
                    "permission": m.permission,
                    "menu_type": m.menu_type,
                    "sort": m.sort,
                    "children": children_of(menus, Some(&m.id)),
                })
            })
            .collect()
    }
    children_of(menus, None)
}

pub(super) async fn save_menu(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut menu): Json<MenuRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    if menu.id.is_empty() {
        menu.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_menu(menu.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": menu })))
}

pub(super) async fn delete_menu(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.delete")?;
    catalog.delete_menu(id).await.map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

//    depts   
pub(super) async fn list_depts(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.access")?;
    let depts = catalog.list_depts().await.map_err(WebError::Internal)?;
    let (data, total) = page_records(depts, &params);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn save_dept(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(users): Inject<SharedUsers>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.update")?;
    if dept.id.is_empty() {
        dept.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_dept(dept.clone())
        .await
        .map_err(WebError::Internal)?;
    refresh_dept_scopes(&**catalog, &**users).await?;
    Ok(Json(json!({ "data": dept })))
}

pub(super) async fn delete_dept(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(users): Inject<SharedUsers>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.delete")?;
    catalog.delete_dept(id).await.map_err(WebError::Internal)?;
    refresh_dept_scopes(&**catalog, &**users).await?;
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
    Inject(catalog): Inject<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let types = catalog
        .list_dict_types()
        .await
        .map_err(WebError::Internal)?;
    let (data, total) = page_records(types, &params);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn save_dict_type(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_dict_type(row.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": row })))
}

pub(super) async fn delete_dict_type(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
    catalog
        .delete_dict_type(id)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn list_dict_items(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let items = catalog
        .list_dict_items(params.get("type_code").map(|s| s.to_string()))
        .await
        .map_err(WebError::Internal)?;
    let (data, total) = page_records(items, &params);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn save_dict_item(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_dict_item(row.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": row })))
}

pub(super) async fn delete_dict_item(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
    catalog
        .delete_dict_item(id)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

//    params   
pub(super) async fn list_params(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.access")?;
    let params_rows = catalog.list_params().await.map_err(WebError::Internal)?;
    let (data, total) = page_records(params_rows, &params);
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn save_param(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut row): Json<ParamRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.update")?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_param(row.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": row })))
}

pub(super) async fn delete_param(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.delete")?;
    catalog.delete_param(id).await.map_err(WebError::Internal)?;
    Ok(Json(json!({ "ok": true })))
}

//    PUT wrappers (path id overrides body id)   
pub(super) async fn save_role_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    users: Inject<SharedUsers>,
    inv: Inject<SharedInvalidation>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    role.id = id;
    save_role(user, catalog, users, inv, Json(role)).await
}

pub(super) async fn save_menu_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut menu): Json<MenuRecord>,
) -> Result<Json<Value>, WebError> {
    menu.id = id;
    save_menu(user, catalog, Json(menu)).await
}

pub(super) async fn save_dept_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    users: Inject<SharedUsers>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    dept.id = id;
    save_dept(user, catalog, users, Json(dept)).await
}

pub(super) async fn save_dict_type_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_type(user, catalog, Json(row)).await
}

pub(super) async fn save_dict_item_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_item(user, catalog, Json(row)).await
}

pub(super) async fn save_param_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut row): Json<ParamRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_param(user, catalog, Json(row)).await
}
