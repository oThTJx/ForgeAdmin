//! User management routes.

use super::{
    public_user, require_perm, SharedCatalog, SharedHasher, SharedInvalidation, SharedUsers,
    LIST_PAGE,
};
use crate::catalog::UserProfileExtra;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{IdempotencyKey, ModuleContext, ModuleId};
use forge_module_messaging_api::{MessageCategory, MessagePublisher, NotifyRequest};
use forge_web::{Inject, Json, Path, Query, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

type SharedPublisher = Arc<dyn MessagePublisher>;

fn system_ctx() -> ModuleContext {
    ModuleContext::system(ModuleId::new("forge.module.system"), Uuid::new_v4().to_string())
}

pub(super) async fn list_users(
    user: CurrentUser,
    Inject(users): Inject<SharedUsers>,
    Inject(catalog): Inject<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.access")?;
    let page = crate::paging::parse(&params, LIST_PAGE);
    let (list, total) = users
        .list_page(page.q.clone(), page.start, page.limit)
        .await
        .map_err(WebError::from)?;
    let mut data = Vec::with_capacity(list.len());
    for u in &list {
        let extra = catalog
            .get_user_extra(u.id.clone())
            .await
            .map_err(WebError::Internal)?;
        data.push(public_user(u, &extra));
    }
    Ok(Json(json!({ "data": data, "total": total })))
}

#[derive(Deserialize)]
pub(super) struct UserWrite {
    username: String,
    password: Option<String>,
    status: Option<String>,
    role_ids: Option<Vec<String>>,
    dept_id: Option<String>,
    allowed_entries: Option<Vec<String>>,
    attrs: Option<BTreeMap<String, String>>,
    locale: Option<String>,
}

pub(super) async fn create_user(
    user: CurrentUser,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(publisher): Inject<SharedPublisher>,
    Inject(audit): Inject<SharedAudit>,
    Json(input): Json<UserWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.create")?;
    if users
        .find_by_username(&input.username)
        .await
        .map_err(WebError::from)?
        .is_some()
    {
        return Err(WebError::Conflict("username already exists".into()));
    }
    let id = Uuid::new_v4().to_string();
    let password = input
        .password
        .filter(|p| !p.is_empty())
        .ok_or_else(|| WebError::BadRequest("password required".into()))?;
    forge_auth::validate_password(&password).map_err(WebError::BadRequest)?;
    let locale = input
        .locale
        .clone()
        .filter(|l| l == "zh-CN" || l == "en-US")
        .unwrap_or_else(|| "zh-CN".into());
    let role_ids = input.role_ids.unwrap_or_default();
    let dept_id = input.dept_id.filter(|d| !d.trim().is_empty());
    let permissions = catalog
        .permissions_for_roles(role_ids.clone())
        .await
        .map_err(WebError::Internal)?;
    let changing_tenant = input
        .attrs
        .as_ref()
        .map(|m| m.contains_key("tenant"))
        .unwrap_or(false);
    crate::validate_user_mutation(crate::UserMutationCheck {
        actor_id: &user.user.id,
        actor_permissions: &user.user.permissions,
        target_id: "", // create: never self
        changing_roles: !role_ids.is_empty(),
        changing_status: input.status.is_some(),
        changing_tenant,
        resulting_permissions: &permissions,
    })
    .map_err(WebError::Forbidden)?;
    let mut attrs = forge_kernel::core::AttrMap::new();
    if let Some(map) = input.attrs {
        crate::reject_protected_attrs(map.keys().map(|s| s.as_str())).map_err(WebError::Forbidden)?;
        for (k, v) in map {
            attrs.insert(k, v);
        }
    }
    sync_dept_scope(&mut attrs, &**catalog, dept_id.as_deref()).await?;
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
        allowed_entries: input
            .allowed_entries
            .unwrap_or_else(|| vec!["admin".into()]),
        locale,
    };
    users.save(account.clone()).await.map_err(WebError::from)?;
    catalog
        .set_user_extra(id.clone(), UserProfileExtra { role_ids, dept_id })
        .await
        .map_err(WebError::Internal)?;
    let extra = catalog
        .get_user_extra(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let welcome = welcome_notify(&id, &account.locale);
    let key = IdempotencyKey::new(format!("welcome:{id}"))
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let _ = publisher
        .notify_user(&system_ctx(), &key, welcome)
        .await;
    let data = public_user(&account, &extra);
    append_audit(
        &**audit,
        Some(&user.user.id),
        "system.users",
        Some(&id),
        "create",
        None,
        Some(data.clone()),
    )
    .await?;
    Ok(Json(json!({ "data": data })))
}

pub(super) async fn update_user(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Inject(catalog): Inject<SharedCatalog>,
    Inject(inv): Inject<SharedInvalidation>,
    Inject(audit): Inject<SharedAudit>,
    Json(input): Json<UserWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    let before_extra = catalog
        .get_user_extra(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let before = public_user(&account, &before_extra);
    if input.username != account.username {
        if let Some(existing) = users
            .find_by_username(&input.username)
            .await
            .map_err(WebError::from)?
        {
            if existing.id != id {
                return Err(WebError::Conflict("username already exists".into()));
            }
        }
    }
    account.username = input.username;
    let mut revoke_sessions = false;
    let previous_status = account.status;
    let previous_entries = account.allowed_entries.clone();
    let changing_roles = input.role_ids.is_some();
    let changing_status = input.status.is_some();
    let changing_tenant = input
        .attrs
        .as_ref()
        .map(|m| m.contains_key("tenant"))
        .unwrap_or(false);

    let mut pending_permissions = account.permissions.clone();
    let mut extra = catalog
        .get_user_extra(id.clone())
        .await
        .map_err(WebError::Internal)?;
    if let Some(role_ids) = &input.role_ids {
        pending_permissions = catalog
            .permissions_for_roles(role_ids.clone())
            .await
            .map_err(WebError::Internal)?;
    }
    crate::validate_user_mutation(crate::UserMutationCheck {
        actor_id: &user.user.id,
        actor_permissions: &user.user.permissions,
        target_id: &id,
        changing_roles,
        changing_status,
        changing_tenant,
        resulting_permissions: &pending_permissions,
    })
    .map_err(WebError::Forbidden)?;

    if let Some(pw) = input.password {
        if !pw.is_empty() {
            forge_auth::validate_password(&pw).map_err(WebError::BadRequest)?;
            account.password = hasher.hash(&pw).map_err(WebError::from)?;
            revoke_sessions = true;
        }
    }
    if let Some(status) = input.status {
        account.status = if status == "disabled" {
            UserStatus::Disabled
        } else {
            UserStatus::Active
        };
        if account.status == UserStatus::Disabled && previous_status != UserStatus::Disabled {
            revoke_sessions = true;
        }
    }
    if let Some(role_ids) = input.role_ids {
        let new_permissions = pending_permissions.clone();
        // Only invalidate sessions when roles or resulting permissions actually change.
        let changed = extra.role_ids != role_ids || account.permissions != new_permissions;
        extra.role_ids = role_ids;
        account.permissions = new_permissions;
        if changed {
            account.perm_version = account.perm_version.saturating_add(1);
            revoke_sessions = true;
        }
    }
    if let Some(dept) = input.dept_id {
        extra.dept_id = (!dept.trim().is_empty()).then_some(dept);
    }
    if let Some(entries) = input.allowed_entries {
        if entries != previous_entries {
            revoke_sessions = true;
        }
        account.allowed_entries = entries;
    }
    if let Some(loc) = input.locale.as_deref() {
        if loc == "zh-CN" || loc == "en-US" {
            account.locale = loc.to_string();
        }
    }
    if let Some(map) = input.attrs {
        crate::reject_protected_attrs(map.keys().map(|s| s.as_str())).map_err(WebError::Forbidden)?;
        let mut attrs = forge_kernel::core::AttrMap::new();
        for (k, v) in map {
            attrs.insert(k, v);
        }
        account.attrs = attrs;
    }
    // Dept may change independently of attrs; keep both denormalized keys fresh.
    sync_dept_scope(&mut account.attrs, &**catalog, extra.dept_id.as_deref()).await?;
    users.save(account.clone()).await.map_err(WebError::from)?;
    catalog
        .set_user_extra(id.clone(), extra.clone())
        .await
        .map_err(WebError::Internal)?;
    if revoke_sessions {
        let _ = inv.revoke_user_sessions(&id).await;
    }
    let after = public_user(&account, &extra);
    append_audit(
        &**audit,
        Some(&user.user.id),
        "system.users",
        Some(&id),
        "update",
        Some(before),
        Some(after.clone()),
    )
    .await?;
    Ok(Json(json!({ "data": after })))
}

pub(super) async fn delete_user(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(users): Inject<SharedUsers>,
    Inject(inv): Inject<SharedInvalidation>,
    Inject(audit): Inject<SharedAudit>,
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
    append_audit(
        &**audit,
        Some(&user.user.id),
        "system.users",
        Some(&id),
        "delete",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// Mirror the user's dept and its inclusive subtree into identity attrs so
/// `PermissionPolicy::scope_by_dept` can filter without async lookups.
async fn sync_dept_scope(
    attrs: &mut forge_kernel::core::AttrMap,
    catalog: &dyn crate::catalog::CatalogStore,
    dept_id: Option<&str>,
) -> Result<(), WebError> {
    use crate::dept_scope::{encode, subtree_ids, DEPT_ATTR, DEPT_SCOPE_ATTR};
    let Some(dept) = dept_id else {
        attrs.remove(DEPT_ATTR);
        attrs.remove(DEPT_SCOPE_ATTR);
        return Ok(());
    };
    let depts = catalog.list_depts().await.map_err(WebError::Internal)?;
    attrs.insert(DEPT_ATTR, dept);
    attrs.insert(DEPT_SCOPE_ATTR, encode(&subtree_ids(&depts, dept)));
    Ok(())
}

pub(super) async fn reset_password(
    user: CurrentUser,
    Path(id): Path<String>,
    Inject(users): Inject<SharedUsers>,
    Inject(hasher): Inject<SharedHasher>,
    Inject(inv): Inject<SharedInvalidation>,
    Inject(publisher): Inject<SharedPublisher>,
    Inject(audit): Inject<SharedAudit>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    let new_password = body
        .get("password")
        .and_then(|v| v.as_str())
        .filter(|p| !p.is_empty())
        .ok_or_else(|| WebError::BadRequest("password required".into()))?;
    forge_auth::validate_password(new_password).map_err(WebError::BadRequest)?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    account.password = hasher.hash(new_password).map_err(WebError::from)?;
    let locale = account.locale.clone();
    users.save(account).await.map_err(WebError::from)?;
    let _ = inv.revoke_user_sessions(&id).await;
    let note = if locale.starts_with("en") {
        NotifyRequest::in_app(
            id.clone(),
            "Password reset",
            "An administrator reset your password. Sign in with the new one.",
        )
        .with_category(MessageCategory::Security)
        .with_source("forge.module.system")
    } else {
        NotifyRequest::in_app(
            id.clone(),
            "密码已重置",
            "管理员重置了你的登录密码，请使用新密码重新登录。",
            )
        .with_category(MessageCategory::Security)
        .with_source("forge.module.system")
    };
    let key = IdempotencyKey::new(format!("pwreset:{id}:{}", Uuid::new_v4()))
        .map_err(|e| WebError::BadRequest(e.to_string()))?;
    let _ = publisher.notify_user(&system_ctx(), &key, note).await;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "system.users",
        Some(&id),
        "reset_password",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// First-login welcome message, localized to the target account.
fn welcome_notify(user_id: &str, locale: &str) -> NotifyRequest {
    if locale.starts_with("en") {
        NotifyRequest::in_app(
            user_id,
            "Welcome",
            "Your account is ready. You can change your password in Profile.",
        )
        .with_level("success")
        .with_link("/profile")
        .with_category(MessageCategory::System)
        .with_source("forge.module.system")
    } else {
        NotifyRequest::in_app(
            user_id,
            "欢迎使用",
            "账号已创建，可在个人中心修改密码。",
        )
        .with_level("success")
        .with_link("/profile")
        .with_category(MessageCategory::System)
        .with_source("forge.module.system")
    }
}
