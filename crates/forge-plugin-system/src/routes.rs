//! System HTTP routes contributed into AdminPluginBag.

use crate::catalog::{
    DeptRecord, DictItemRecord, DictTypeRecord, LoginLogRecord, MenuRecord, ParamRecord, RoleRecord,
    SystemCatalog, UserProfileExtra,
};
use forge_admin::{
    mount_audit_log, AdminPrincipal, AdminRuntime, PermissionPolicy,
};
use forge_auth::{
    unix_now, AuthGateway, CurrentUser, PasswordHasher, SessionStore, SharedAuth, UserAccount,
    UserDirectory, UserStatus,
};
use forge_core::{permissions_grant, SessionInvalidation};
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Query, Router, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

pub type SharedCatalog = Arc<SystemCatalog>;
pub type SharedUsers = Arc<dyn UserDirectory>;
pub type SharedSessions = Arc<dyn SessionStore>;
pub type SharedHasher = Arc<dyn PasswordHasher>;
pub type SharedInvalidation = Arc<dyn SessionInvalidation>;

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

fn public_user(u: &UserAccount, extra: &UserProfileExtra) -> Value {
    json!({
        "id": u.id,
        "username": u.username,
        "status": match u.status { UserStatus::Active => "active", UserStatus::Disabled => "disabled" },
        "permissions": u.permissions,
        "perm_version": u.perm_version,
        "attrs": u.attrs.iter().map(|(k,v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_,_>>(),
        "allowed_entries": u.allowed_entries,
        "role_ids": extra.role_ids,
        "dept_id": extra.dept_id,
    })
}

#[derive(Deserialize)]
struct LoginIn {
    username: String,
    password: String,
    entry: Option<String>,
}

async fn login(
    Inject(auth): Inject<SharedAuth>,
    Inject(catalog): Inject<SharedCatalog>,
    Json(input): Json<LoginIn>,
) -> Result<Json<Value>, WebError> {
    match auth
        .login_with_entry(&input.username, &input.password, input.entry.as_deref())
        .await
    {
        Ok(session) => {
            catalog.append_login_log(LoginLogRecord {
                id: Uuid::new_v4().to_string(),
                username: input.username,
                user_id: Some(session.user_id.clone()),
                success: true,
                message: "ok".into(),
                at_unix: unix_now(),
                entry: session.entry_id.clone(),
            });
            Ok(Json(json!({
                "token": session.session_id,
                "expires_at": session.expires_at_unix,
            })))
        }
        Err(e) => {
            catalog.append_login_log(LoginLogRecord {
                id: Uuid::new_v4().to_string(),
                username: input.username,
                user_id: None,
                success: false,
                message: e.to_string(),
                at_unix: unix_now(),
                entry: input.entry,
            });
            Err(WebError::from(e))
        }
    }
}

async fn me(user: CurrentUser, Inject(catalog): Inject<SharedCatalog>) -> Json<Value> {
    let extra = catalog.get_user_extra(&user.user.id);
    Json(public_user(&user.user, &extra))
}

async fn logout(
    user: CurrentUser,
    Inject(auth): Inject<dyn AuthGateway>,
) -> Result<Json<Value>, WebError> {
    auth.logout(&user.session_id)
        .await
        .map_err(WebError::from)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ChangePasswordIn {
    old_password: String,
    new_password: String,
}

async fn change_password(
    user: CurrentUser,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Inject(inv): Inject<SharedInvalidation>,
    Json(input): Json<ChangePasswordIn>,
) -> Result<Json<Value>, WebError> {
    let mut account = users
        .find_by_id(&user.user.id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    let ok = hasher
        .verify(&input.old_password, &account.password)
        .map_err(WebError::from)?;
    if !ok {
        return Err(WebError::Unauthorized("bad password".into()));
    }
    account.password = hasher
        .hash(&input.new_password)
        .map_err(WebError::from)?;
    users.save(account).await.map_err(WebError::from)?;
    let _ = inv.revoke_user_sessions(&user.user.id).await;
    Ok(Json(json!({ "ok": true })))
}

async fn list_users(
    user: CurrentUser,
    Inject(users): Inject<SharedUsers>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.access")?;
    let list = users.list().await.map_err(WebError::from)?;
    let data: Vec<_> = list
        .iter()
        .map(|u| public_user(u, &catalog.get_user_extra(&u.id)))
        .collect();
    Ok(Json(json!({ "data": data, "total": data.len() })))
}

#[derive(Deserialize)]
struct UserWrite {
    username: String,
    password: Option<String>,
    status: Option<String>,
    role_ids: Option<Vec<String>>,
    dept_id: Option<String>,
    allowed_entries: Option<Vec<String>>,
    attrs: Option<BTreeMap<String, String>>,
}

async fn create_user(
    user: CurrentUser,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Inject(catalog): Inject<SharedCatalog>,
    Json(input): Json<UserWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.create")?;
    let id = Uuid::new_v4().to_string();
    let password = input.password.unwrap_or_else(|| "ChangeMe123!".into());
    let role_ids = input.role_ids.unwrap_or_default();
    let permissions = catalog.permissions_for_roles(&role_ids);
    let mut attrs = forge_core::AttrMap::new();
    if let Some(map) = input.attrs {
        for (k, v) in map {
            attrs.insert(k, v);
        }
    }
    if let Some(dept) = &input.dept_id {
        attrs.insert("dept_id", dept.clone());
    }
    let account = UserAccount {
        id: id.clone(),
        username: input.username,
        password: hasher.hash(&password).map_err(WebError::from)?,
        status: if input.status.as_deref() == Some("disabled") {
            UserStatus::Disabled
        } else {
            UserStatus::Active
        },
        permissions,
        perm_version: 1,
        deleted: false,
        attrs,
        allowed_entries: input.allowed_entries.unwrap_or_else(|| vec!["admin".into()]),
    };
    users.save(account.clone()).await.map_err(WebError::from)?;
    catalog.set_user_extra(
        &id,
        UserProfileExtra {
            role_ids,
            dept_id: input.dept_id,
        },
    );
    Ok(Json(json!({ "data": public_user(&account, &catalog.get_user_extra(&id)) })))
}

async fn update_user(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(inv): Inject<SharedInvalidation>,
    Json(input): Json<UserWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    account.username = input.username;
    if let Some(pw) = input.password {
        if !pw.is_empty() {
            account.password = hasher.hash(&pw).map_err(WebError::from)?;
        }
    }
    if let Some(status) = input.status {
        account.status = if status == "disabled" {
            UserStatus::Disabled
        } else {
            UserStatus::Active
        };
    }
    let mut extra = catalog.get_user_extra(&id);
    if let Some(role_ids) = input.role_ids {
        extra.role_ids = role_ids;
        account.permissions = catalog.permissions_for_roles(&extra.role_ids);
        account.perm_version = account.perm_version.saturating_add(1);
        let _ = inv.revoke_user_sessions(&id).await;
    }
    if input.dept_id.is_some() {
        extra.dept_id = input.dept_id.clone();
    }
    if let Some(entries) = input.allowed_entries {
        account.allowed_entries = entries;
    }
    if let Some(map) = input.attrs {
        let mut attrs = forge_core::AttrMap::new();
        for (k, v) in map {
            attrs.insert(k, v);
        }
        if let Some(dept) = &extra.dept_id {
            attrs.insert("dept_id", dept.clone());
        }
        account.attrs = attrs;
    }
    users.save(account.clone()).await.map_err(WebError::from)?;
    catalog.set_user_extra(&id, extra.clone());
    Ok(Json(json!({ "data": public_user(&account, &extra) })))
}

async fn delete_user(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(users): Inject<SharedUsers>,
    Inject(inv): Inject<SharedInvalidation>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.delete")?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    account.deleted = true;
    account.status = UserStatus::Disabled;
    users.save(account).await.map_err(WebError::from)?;
    let _ = inv.revoke_user_sessions(&id).await;
    Ok(Json(json!({ "ok": true })))
}

async fn reset_password(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Inject(inv): Inject<SharedInvalidation>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    let new_password = body
        .get("password")
        .and_then(|v| v.as_str())
        .unwrap_or("ChangeMe123!");
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    account.password = hasher.hash(new_password).map_err(WebError::from)?;
    users.save(account).await.map_err(WebError::from)?;
    let _ = inv.revoke_user_sessions(&id).await;
    Ok(Json(json!({ "ok": true })))
}

// —— roles ——
async fn list_roles(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let data = catalog.list_roles();
    Ok(Json(json!({ "data": data, "total": data.len() })))
}

async fn save_role(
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
    let old = catalog.get_role(&role.id);
    catalog.save_role(role.clone());
    // Re-sync users that hold this role; bump perm_version.
    if old.map(|o| o.permissions != role.permissions).unwrap_or(true) {
        for u in users.list().await.map_err(WebError::from)? {
            let extra = catalog.get_user_extra(&u.id);
            if extra.role_ids.iter().any(|r| r == &role.id) {
                let mut account = u;
                account.permissions = catalog.permissions_for_roles(&extra.role_ids);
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

async fn delete_role(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.delete")?;
    catalog.delete_role(&id);
    Ok(Json(json!({ "ok": true })))
}

async fn list_permission_codes(
    user: CurrentUser,
    Inject(codes): Inject<Arc<Vec<String>>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    Ok(Json(json!({ "data": codes.as_slice() })))
}

// —— menus ——
async fn list_menus_admin(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.access")?;
    let data = catalog.list_menus();
    Ok(Json(json!({ "data": data, "total": data.len() })))
}

async fn menus_tree(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Json<Value> {
    let all = catalog.list_menus();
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
    Json(json!({ "data": build_tree(&allowed) }))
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

async fn save_menu(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut menu): Json<MenuRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    if menu.id.is_empty() {
        menu.id = Uuid::new_v4().to_string();
    }
    catalog.save_menu(menu.clone());
    Ok(Json(json!({ "data": menu })))
}

async fn delete_menu(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.delete")?;
    catalog.delete_menu(&id);
    Ok(Json(json!({ "ok": true })))
}

// —— depts ——
async fn list_depts(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.access")?;
    let data = catalog.list_depts();
    Ok(Json(json!({ "data": data, "total": data.len() })))
}

async fn save_dept(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.update")?;
    if dept.id.is_empty() {
        dept.id = Uuid::new_v4().to_string();
    }
    catalog.save_dept(dept.clone());
    Ok(Json(json!({ "data": dept })))
}

async fn delete_dept(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.delete")?;
    catalog.delete_dept(&id);
    Ok(Json(json!({ "ok": true })))
}

// —— dicts ——
async fn list_dict_types(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let data = catalog.list_dict_types();
    Ok(Json(json!({ "data": data, "total": data.len() })))
}

async fn save_dict_type(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog.save_dict_type(row.clone());
    Ok(Json(json!({ "data": row })))
}

async fn delete_dict_type(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
    catalog.delete_dict_type(&id);
    Ok(Json(json!({ "ok": true })))
}

async fn list_dict_items(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let data = catalog.list_dict_items(q.get("type_code").map(|s| s.as_str()));
    Ok(Json(json!({ "data": data, "total": data.len() })))
}

async fn save_dict_item(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog.save_dict_item(row.clone());
    Ok(Json(json!({ "data": row })))
}

async fn delete_dict_item(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
    catalog.delete_dict_item(&id);
    Ok(Json(json!({ "ok": true })))
}

// —— params ——
async fn list_params(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.access")?;
    let data = catalog.list_params();
    Ok(Json(json!({ "data": data, "total": data.len() })))
}

async fn save_param(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Json(mut row): Json<ParamRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.update")?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog.save_param(row.clone());
    Ok(Json(json!({ "data": row })))
}

async fn delete_param(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.delete")?;
    catalog.delete_param(&id);
    Ok(Json(json!({ "ok": true })))
}

async fn list_login_logs(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.login_log.access")?;
    let data = catalog.list_login_logs();
    Ok(Json(json!({ "data": data, "total": data.len() })))
}

async fn list_sessions(
    user: CurrentUser,
    Inject(sessions): Inject<SharedSessions>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.session.access")?;
    let data = sessions.list_sessions().await.map_err(WebError::from)?;
    let rows: Vec<_> = data
        .into_iter()
        .map(|s| {
            json!({
                "id": s.session_id,
                "user_id": s.user_id,
                "entry_id": s.entry_id,
                "perm_version": s.perm_version,
                "created_at_unix": s.created_at_unix,
                "expires_at_unix": s.expires_at_unix,
            })
        })
        .collect();
    Ok(Json(json!({ "data": rows, "total": rows.len() })))
}

async fn kick_session(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(sessions): Inject<SharedSessions>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.session.kick")?;
    sessions.delete(&id).await.map_err(WebError::from)?;
    Ok(Json(json!({ "ok": true })))
}

async fn dashboard(
    user: CurrentUser,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(users): Inject<SharedUsers>,
    Inject(sessions): Inject<SharedSessions>,
) -> Result<Json<Value>, WebError> {
    let _ = user;
    let uc = users.list().await.map_err(WebError::from)?.len();
    let sc = sessions.list_sessions().await.map_err(WebError::from)?.len();
    Ok(Json(json!({ "data": catalog.dashboard_stats(uc, sc) })))
}

async fn access_check_handler(
    user: CurrentUser,
    Query(q): Query<BTreeMap<String, String>>,
    Inject(admin): Inject<Arc<AdminRuntime<PermissionPolicy>>>,
) -> Result<Json<Value>, WebError> {
    // Permission-code checks (system pages) and Refine resource/action checks.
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

/// Public + protected system routes (host merges; auth layer applied by host on protected nest).
pub fn public_routes() -> Router {
    Router::new().post("/auth/login", HandlerFnBody::new(login))
}

pub fn protected_routes() -> Router {
    Router::new()
        .get("/auth/me", HandlerFn::new(me))
        .post("/auth/logout", HandlerFn::new(logout))
        .post("/auth/change-password", HandlerFnBody::new(change_password))
        .get("/admin/access", HandlerFn::new(access_check_handler))
        .get("/admin/menus/tree", HandlerFn::new(menus_tree))
        .get("/admin/dashboard", HandlerFn::new(dashboard))
        .get("/admin/users", HandlerFn::new(list_users))
        .post("/admin/users", HandlerFnBody::new(create_user))
        .put("/admin/users/{id}", HandlerFnBody::new(update_user))
        .delete("/admin/users/{id}", HandlerFn::new(delete_user))
        .post(
            "/admin/users/{id}/reset-password",
            HandlerFnBody::new(reset_password),
        )
        .get("/admin/roles", HandlerFn::new(list_roles))
        .post("/admin/roles", HandlerFnBody::new(save_role))
        .put("/admin/roles/{id}", HandlerFnBody::new(save_role_put))
        .delete("/admin/roles/{id}", HandlerFn::new(delete_role))
        .get("/admin/permission-codes", HandlerFn::new(list_permission_codes))
        .get("/admin/menus", HandlerFn::new(list_menus_admin))
        .post("/admin/menus", HandlerFnBody::new(save_menu))
        .put("/admin/menus/{id}", HandlerFnBody::new(save_menu_put))
        .delete("/admin/menus/{id}", HandlerFn::new(delete_menu))
        .get("/admin/depts", HandlerFn::new(list_depts))
        .post("/admin/depts", HandlerFnBody::new(save_dept))
        .put("/admin/depts/{id}", HandlerFnBody::new(save_dept_put))
        .delete("/admin/depts/{id}", HandlerFn::new(delete_dept))
        .get("/admin/dict-types", HandlerFn::new(list_dict_types))
        .post("/admin/dict-types", HandlerFnBody::new(save_dict_type))
        .put("/admin/dict-types/{id}", HandlerFnBody::new(save_dict_type_put))
        .delete("/admin/dict-types/{id}", HandlerFn::new(delete_dict_type))
        .get("/admin/dict-items", HandlerFn::new(list_dict_items))
        .post("/admin/dict-items", HandlerFnBody::new(save_dict_item))
        .put("/admin/dict-items/{id}", HandlerFnBody::new(save_dict_item_put))
        .delete("/admin/dict-items/{id}", HandlerFn::new(delete_dict_item))
        .get("/admin/params", HandlerFn::new(list_params))
        .post("/admin/params", HandlerFnBody::new(save_param))
        .put("/admin/params/{id}", HandlerFnBody::new(save_param_put))
        .delete("/admin/params/{id}", HandlerFn::new(delete_param))
        .get("/admin/login-logs", HandlerFn::new(list_login_logs))
        .get("/admin/sessions", HandlerFn::new(list_sessions))
        .delete("/admin/sessions/{id}", HandlerFn::new(kick_session))
        .merge(mount_audit_log::<PermissionPolicy>())
}

async fn save_role_put(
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

async fn save_menu_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut menu): Json<MenuRecord>,
) -> Result<Json<Value>, WebError> {
    menu.id = id;
    save_menu(user, catalog, Json(menu)).await
}

async fn save_dept_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    dept.id = id;
    save_dept(user, catalog, Json(dept)).await
}

async fn save_dict_type_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_type(user, catalog, Json(row)).await
}

async fn save_dict_item_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_item(user, catalog, Json(row)).await
}

async fn save_param_put(
    user: CurrentUser,
    Path(id): Path<String>,
    catalog: Inject<SharedCatalog>,
    Json(mut row): Json<ParamRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_param(user, catalog, Json(row)).await
}
