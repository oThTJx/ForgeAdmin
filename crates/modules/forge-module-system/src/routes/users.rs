//! User management routes.

use super::{
    public_user, require_perm, SharedCatalog, SharedHasher, SharedInvalidation, SharedPublisher,
    SharedUsers, LIST_PAGE,
};
use crate::catalog::UserProfileExtra;
use crate::tenant::{
    access_filter, access_visible, actor_access, resolve_write_tenant, SharedTenantScope,
};
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_kernel::core::{IdempotencyKey, ModuleContext, ModuleId};
use forge_module_messaging_api::{MessageCategory, NotifyRequest};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

fn system_ctx() -> ModuleContext {
    ModuleContext::system(
        ModuleId::new("forge.module.system"),
        Uuid::new_v4().to_string(),
    )
}

pub(super) async fn list_users(
    user: CurrentUser,
    State(users): State<SharedUsers>,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.access")?;
    let access = actor_access(&user, &scope)?;
    let page = crate::paging::parse(&params, LIST_PAGE)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let (list, total) = match access_filter(access.as_ref()) {
        // Isolate **before** paging: slicing first and filtering afterwards would
        // report a deployment-wide `total` and shift the page window per tenant.
        Some(tenant) => {
            let needle = page.q.as_ref().map(|q| q.to_lowercase());
            let mut all: Vec<_> = users
                .list()
                .await
                .map_err(WebError::from)?
                .into_iter()
                .filter(|u| u.attrs.get("tenant") == Some(tenant))
                .filter(|u| {
                    needle
                        .as_ref()
                        .map(|n| u.username.to_lowercase().contains(n))
                        .unwrap_or(true)
                })
                .collect();
            all.sort_by(|a, b| a.username.cmp(&b.username));
            let total = all.len() as u64;
            let list = all
                .into_iter()
                .skip(page.start as usize)
                .take(page.limit as usize)
                .collect();
            (list, total)
        }
        None => users
            .list_page(page.q.clone(), page.start, page.limit)
            .await
            .map_err(WebError::from)?,
    };
    // One assignment-table read for the whole page instead of a per-user lookup.
    let extras: BTreeMap<String, UserProfileExtra> = catalog
        .list_user_extras()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .collect();
    let mut data = Vec::with_capacity(list.len());
    for u in &list {
        let extra = extras.get(&u.id).cloned().unwrap_or_default();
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
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(catalog): State<SharedCatalog>,
    State(publisher): State<SharedPublisher>,
    State(audit): State<SharedAudit>,
    State(tenant_scope): State<SharedTenantScope>,
    Json(input): Json<UserWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.create")?;
    let requested_tenant = input
        .attrs
        .as_ref()
        .and_then(|map| map.get("tenant"))
        .cloned();
    let tenant = resolve_write_tenant(&user, &tenant_scope, requested_tenant.as_deref())?;
    if let Some(tenant) = &tenant {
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
    // Resolve permissions **and** data scope together so both land in the single
    // `users.save` below.
    let (permissions, scope) = crate::authz_sync::resolve_user_authz(&*catalog, &role_ids)
        .await
        .map_err(WebError::Internal)?;
    // A role set may grant permissions the actor holds but a data scope wider
    // than the actor's own — role assignment must not become a scope escalation.
    crate::validate_scope_escalation(
        &user.user.permissions,
        &user.user.attrs,
        scope.data_scope,
        &scope.dept_ids,
    )
    .map_err(WebError::Forbidden)?;
    let changing_tenant = requested_tenant.is_some();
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
        let map: BTreeMap<String, String> =
            map.into_iter().filter(|(key, _)| key != "tenant").collect();
        crate::reject_protected_attrs(map.keys().map(|s| s.as_str()))
            .map_err(WebError::Forbidden)?;
        for (k, v) in map {
            if k == "tenant" {
                continue;
            }
            attrs.insert(k, v);
        }
    }
    if let Some(tenant) = &tenant {
        attrs.insert("tenant", tenant.as_str());
    }
    validate_dept_tenant(tenant.as_deref(), &*catalog, dept_id.as_deref()).await?;
    sync_dept_scope(&mut attrs, &*catalog, dept_id.as_deref()).await?;
    write_scope_attrs(&mut attrs, &scope);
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
    let _ = publisher.notify_user(&system_ctx(), &key, welcome).await;
    let data = public_user(&account, &extra);
    append_audit(
        &*audit,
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
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(catalog): State<SharedCatalog>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    State(scope): State<SharedTenantScope>,
    Json(input): Json<UserWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    // Tenant isolation runs first: a cross-tenant target is reported as missing
    // (404), so probing cannot even confirm the account exists — and the builtin
    // guard below never hints at it either.
    let access = actor_access(&user, &scope)?;
    if !access_visible(access.as_ref(), account.attrs.get("tenant")) {
        return Err(WebError::NotFound);
    }
    let before_extra = catalog
        .get_user_extra(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let before = public_user(&account, &before_extra);
    // The bootstrap administrator is frozen: its identity, status, role set,
    // department and entry allowlist are not editable (password reset stays
    // available).
    if crate::is_builtin_user(&id)
        && (input.status.is_some()
            || input.role_ids.is_some()
            || input.dept_id.is_some()
            || input.allowed_entries.is_some()
            || input.username != account.username)
    {
        return Err(WebError::Forbidden("builtin_user_protected".into()));
    }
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
    let requested_tenant = input
        .attrs
        .as_ref()
        .and_then(|map| map.get("tenant"))
        .cloned();
    let changing_tenant = scope.required && requested_tenant.is_some();
    let target_tenant = if changing_tenant {
        resolve_write_tenant(&user, &scope, requested_tenant.as_deref())?
    } else {
        account.attrs.get("tenant").map(str::to_string)
    };
    if changing_tenant {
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
    }

    let mut extra = before_extra;
    // Re-enabling a disabled account re-materializes its authorization too: a
    // disabled account is skipped by role/menu propagation (`authz_sync`), so
    // its stored permissions and scope may have gone stale while it was off.
    let next_status = input.status.as_deref().map(|status| {
        if status == "disabled" {
            UserStatus::Disabled
        } else {
            UserStatus::Active
        }
    });
    let re_enabling =
        next_status == Some(UserStatus::Active) && previous_status == UserStatus::Disabled;
    let materialize_roles = input.role_ids.clone().or_else(|| {
        if re_enabling {
            Some(extra.role_ids.clone())
        } else {
            None
        }
    });
    let mut pending_permissions = account.permissions.clone();
    let mut resolved_scope = None;
    if let Some(role_ids) = &materialize_roles {
        let (permissions, scope) = crate::authz_sync::resolve_user_authz(&*catalog, role_ids)
            .await
            .map_err(WebError::Internal)?;
        // The roles may grant a data scope wider than the actor's own.
        crate::validate_scope_escalation(
            &user.user.permissions,
            &user.user.attrs,
            scope.data_scope,
            &scope.dept_ids,
        )
        .map_err(WebError::Forbidden)?;
        pending_permissions = permissions;
        resolved_scope = Some(scope);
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

    // Guard the deployment's last super administrator: disabling the account or
    // leaving it without an active builtin role would lock everyone out. The
    // guard is deployment-wide (R12), and it is skipped outright for a target
    // that is not currently a super administrator — the common case, and one that
    // must not pay for a full super-admin scan.
    let drops_super = if input.status.as_deref() == Some("disabled") {
        true
    } else if let Some(role_ids) = &input.role_ids {
        !retains_super_admin(&*catalog, role_ids, &pending_permissions).await?
    } else {
        false
    };
    if drops_super {
        let target_is_super =
            retains_super_admin(&*catalog, &extra.role_ids, &account.permissions).await?;
        if target_is_super {
            let supers = crate::authz_sync::super_admin_ids(&*catalog, &*users)
                .await
                .map_err(WebError::Internal)?;
            if crate::would_remove_last_super_admin(&supers, &id, false) {
                return Err(WebError::Forbidden("last_super_admin".into()));
            }
        }
    }

    if let Some(pw) = input.password {
        if !pw.is_empty() {
            forge_auth::validate_password(&pw).map_err(WebError::BadRequest)?;
            account.password = hasher.hash(&pw).map_err(WebError::from)?;
            revoke_sessions = true;
        }
    }
    if let Some(status) = next_status {
        account.status = status;
        if account.status == UserStatus::Disabled && previous_status != UserStatus::Disabled {
            revoke_sessions = true;
        }
    }
    if let Some(role_ids) = materialize_roles {
        let new_permissions = pending_permissions.clone();
        // Roles, materialized permissions and materialized scope all land in the
        // same save; only a real change bumps `perm_version` (once) and revokes.
        let mut changed = extra.role_ids != role_ids || account.permissions != new_permissions;
        if let Some(scope) = &resolved_scope {
            changed |= !scope_matches(&account.attrs, scope);
        }
        extra.role_ids = role_ids;
        account.permissions = new_permissions;
        if let Some(scope) = resolved_scope.take() {
            write_scope_attrs(&mut account.attrs, &scope);
        }
        if changed {
            account.perm_version = account.perm_version.saturating_add(1);
            revoke_sessions = true;
        }
    }
    if let Some(dept) = input.dept_id {
        let next = (!dept.trim().is_empty()).then_some(dept);
        // Only a *changed* assignment is validated. A form re-sends the stored
        // value on every edit, and a stored stored dept (a row from before the
        // required-mode flip, still carrying a NULL tenant) would otherwise make
        // the account un-updatable forever.
        if next != extra.dept_id || changing_tenant {
            validate_dept_tenant(target_tenant.as_deref(), &*catalog, next.as_deref()).await?;
        }
        extra.dept_id = next;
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
        let map: BTreeMap<String, String> =
            map.into_iter().filter(|(key, _)| key != "tenant").collect();
        crate::reject_protected_attrs(map.keys().map(|s| s.as_str()))
            .map_err(WebError::Forbidden)?;
        // A whole-map profile replacement must not wipe server-owned attrs:
        // otherwise a plain profile edit would drop the data scope and leave the
        // account on the single-owner fallback.
        let preserved: Vec<(String, String)> = SERVER_OWNED_ATTRS
            .iter()
            .filter_map(|key| {
                account
                    .attrs
                    .get(key)
                    .map(|value| ((*key).to_string(), value.to_string()))
            })
            .collect();
        let mut attrs = forge_kernel::core::AttrMap::new();
        for (k, v) in map {
            if k == "tenant" {
                continue;
            }
            attrs.insert(k, v);
        }
        for (k, v) in preserved {
            attrs.insert(k, v);
        }
        account.attrs = attrs;
    }
    if changing_tenant {
        match &target_tenant {
            Some(tenant) => {
                account.attrs.insert("tenant", tenant.as_str());
            }
            None => {
                account.attrs.remove("tenant");
            }
        }
        account.perm_version = account.perm_version.saturating_add(1);
        revoke_sessions = true;
    }
    // Dept may change independently of attrs; keep both denormalized keys fresh.
    sync_dept_scope(&mut account.attrs, &*catalog, extra.dept_id.as_deref()).await?;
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
        &*audit,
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
    State(users): State<SharedUsers>,
    State(catalog): State<SharedCatalog>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    State(scope): State<SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.delete")?;
    let mut account = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    // Tenant isolation before the self/builtin guards: a cross-tenant target is
    // simply missing (404) and must not be distinguishable from an unknown id.
    let access = actor_access(&user, &scope)?;
    if !access_visible(access.as_ref(), account.attrs.get("tenant")) {
        return Err(WebError::NotFound);
    }
    if id == user.user.id {
        return Err(WebError::Forbidden("self_delete".into()));
    }
    if crate::is_builtin_user(&id) {
        return Err(WebError::Forbidden("builtin_user_protected".into()));
    }
    // Deployment-wide (R12), and only scanned when the target is a super admin.
    let extra = catalog
        .get_user_extra(id.clone())
        .await
        .map_err(WebError::Internal)?;
    if retains_super_admin(&*catalog, &extra.role_ids, &account.permissions).await? {
        let supers = crate::authz_sync::super_admin_ids(&*catalog, &*users)
            .await
            .map_err(WebError::Internal)?;
        if crate::would_remove_last_super_admin(&supers, &id, false) {
            return Err(WebError::Forbidden("last_super_admin".into()));
        }
    }
    account.deleted = true;
    account.status = UserStatus::Disabled;
    users.save(account).await.map_err(WebError::from)?;
    let _ = inv.revoke_user_sessions(&id).await;
    append_audit(
        &*audit,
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

/// Attrs the server owns on every account: a client `attrs` map replaces only
/// the free-form remainder, these survive a whole-map profile edit.
///
/// Derived from [`crate::PROTECTED_ATTR_KEYS`] — a key that is not client
/// writable is by definition server owned, so the two lists cannot drift apart.
const SERVER_OWNED_ATTRS: &[&str] = crate::PROTECTED_ATTR_KEYS;

/// Normalized (sorted + deduped) custom department ids of a scope.
fn normalized_depts(scope: &crate::authz_sync::ScopeAttrs) -> Vec<String> {
    let mut depts = scope.dept_ids.clone();
    depts.sort();
    depts.dedup();
    depts
}

/// Write the materialized data scope onto an account (single source of truth
/// for [`crate::SCOPE_ATTR`] / [`crate::SCOPE_DEPTS_ATTR`]).
fn write_scope_attrs(
    attrs: &mut forge_kernel::core::AttrMap,
    scope: &crate::authz_sync::ScopeAttrs,
) {
    attrs.insert(crate::SCOPE_ATTR, scope.data_scope.as_str());
    let depts = normalized_depts(scope);
    if depts.is_empty() {
        attrs.remove(crate::SCOPE_DEPTS_ATTR);
    } else {
        attrs.insert(crate::SCOPE_DEPTS_ATTR, depts.join(","));
    }
}

/// Whether the account already carries exactly this materialized scope.
fn scope_matches(
    attrs: &forge_kernel::core::AttrMap,
    scope: &crate::authz_sync::ScopeAttrs,
) -> bool {
    attrs.get(crate::SCOPE_ATTR) == Some(scope.data_scope.as_str())
        && attrs.get(crate::SCOPE_DEPTS_ATTR).unwrap_or("") == normalized_depts(scope).join(",")
}

/// Whether the new role set still makes the account a super administrator: it
/// must hold a **builtin** role ([`crate::authz_sync::builtin_role_ids`]) *and*
/// the materialized permissions must be the wildcard — a disabled builtin role
/// grants nothing, mirroring [`crate::authz_sync::super_admin_ids`].
async fn retains_super_admin(
    catalog: &dyn crate::catalog::CatalogStore,
    role_ids: &[String],
    permissions: &[String],
) -> Result<bool, WebError> {
    if role_ids.is_empty() {
        return Ok(false);
    }
    let builtin = crate::authz_sync::builtin_role_ids(catalog)
        .await
        .map_err(WebError::Internal)?;
    Ok(role_ids.iter().any(|id| builtin.contains(id))
        && forge_kernel::core::permissions_grant(permissions.iter().map(String::as_str), "*"))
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

/// A user may only be filed under a department of its **own** tenant: the dept
/// subtree becomes the account's data scope, so a foreign department id would
/// widen the holder's row scope into another tenant. Unknown and foreign ids are
/// both reported as missing in required mode.
async fn validate_dept_tenant(
    tenant: Option<&str>,
    catalog: &dyn crate::catalog::CatalogStore,
    dept_id: Option<&str>,
) -> Result<(), WebError> {
    let (Some(tenant), Some(dept_id)) = (tenant, dept_id) else {
        return Ok(());
    };
    let dept = catalog
        .get_dept(dept_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    match dept {
        Some(dept) if dept.tenant_id.as_deref() == Some(tenant) => Ok(()),
        _ => Err(WebError::NotFound),
    }
}

pub(super) async fn reset_password(
    user: CurrentUser,
    Path(id): Path<String>,
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(inv): State<SharedInvalidation>,
    State(publisher): State<SharedPublisher>,
    State(audit): State<SharedAudit>,
    State(scope): State<SharedTenantScope>,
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
    // A reset is a user write: it must not cross the tenant boundary (a foreign
    // password reset would be a full account takeover).
    let access = actor_access(&user, &scope)?;
    if !access_visible(access.as_ref(), account.attrs.get("tenant")) {
        return Err(WebError::NotFound);
    }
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
        &*audit,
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
        NotifyRequest::in_app(user_id, "欢迎使用", "账号已创建，可在个人中心修改密码。")
            .with_level("success")
            .with_link("/profile")
            .with_category(MessageCategory::System)
            .with_source("forge.module.system")
    }
}

#[cfg(test)]
mod user_route_tests {
    use super::*;
    use crate::catalog::{CatalogStore, MemoryCatalog, RoleRecord};
    use crate::role_model::{DataScope, RoleStatus};
    use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
    use forge_auth::{MemoryUserDirectory, PlaintextPasswordHasher};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::atomic::{AtomicUsize, Ordering};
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
            allowed_entries: vec!["admin".into()],
            locale: "zh-CN".into(),
        }
    }

    fn actor(id: &str, permissions: &[&str]) -> CurrentUser {
        actor_of(account(id, permissions))
    }

    fn actor_of(user: UserAccount) -> CurrentUser {
        let attrs = user.attrs.clone();
        CurrentUser {
            session_id: "s1".into(),
            identity: Identity {
                user_id: Some(user.id.clone()),
                entry: None,
                attrs,
                perm_version: user.perm_version,
            },
            user,
        }
    }

    fn users() -> SharedUsers {
        Arc::new(MemoryUserDirectory::new())
    }

    fn hasher() -> SharedHasher {
        Arc::new(PlaintextPasswordHasher)
    }

    fn audit() -> SharedAudit {
        MemoryAuditLog::shared() as SharedAudit
    }

    /// `SessionInvalidation` double counting revocations.
    #[derive(Default)]
    struct CountingInv {
        revokes: AtomicUsize,
    }

    fn inv() -> Arc<CountingInv> {
        Arc::new(CountingInv::default())
    }

    impl forge_kernel::core::SessionInvalidation for CountingInv {
        fn revoke_user_sessions<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>
        {
            Box::pin(async move {
                self.revokes.fetch_add(1, Ordering::SeqCst);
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

    async fn add_role(catalog: &MemoryCatalog, id: &str, builtin: bool, scope: DataScope) {
        catalog
            .save_role(RoleRecord {
                id: id.into(),
                name: id.into(),
                builtin,
                data_scope: scope,
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();
    }

    /// Role whose single menu node publishes `permission` (the RBAC v2 grant
    /// source) with `scope` / `dept_ids` as its data scope.
    async fn add_role_with_menu(
        catalog: &MemoryCatalog,
        role_id: &str,
        permission: &str,
        scope: DataScope,
        dept_ids: &[&str],
    ) {
        let menu_id = format!("{role_id}-menu");
        catalog
            .save_menu(crate::catalog::MenuRecord {
                id: menu_id.clone(),
                title: role_id.into(),
                menu_type: "menu".into(),
                permission: Some(permission.into()),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: role_id.into(),
                name: role_id.into(),
                menu_ids: vec![menu_id],
                data_scope: scope,
                dept_ids: dept_ids.iter().map(|d| (*d).to_string()).collect(),
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();
    }

    async fn add_user(users: &dyn forge_auth::UserDirectory, account: UserAccount) {
        users.save(account).await.unwrap();
    }

    async fn assign(catalog: &MemoryCatalog, user_id: &str, role_ids: &[&str]) {
        catalog
            .set_user_extra(
                user_id.into(),
                UserProfileExtra {
                    role_ids: role_ids.iter().map(|r| (*r).to_string()).collect(),
                    dept_id: None,
                },
            )
            .await
            .unwrap();
    }

    fn write(username: &str) -> UserWrite {
        UserWrite {
            username: username.into(),
            password: None,
            status: None,
            role_ids: None,
            dept_id: None,
            allowed_entries: None,
            attrs: None,
            locale: None,
        }
    }

    /// `MessagePublisher` double: the welcome notice is fire-and-forget.
    struct NoopPublisher;

    impl forge_module_messaging_api::MessagePublisher for NoopPublisher {
        fn notify_user<'a>(
            &'a self,
            _ctx: &'a ModuleContext,
            _key: &'a IdempotencyKey,
            _req: NotifyRequest,
        ) -> forge_module_messaging_api::MsgFuture<'a, String> {
            Box::pin(async { Ok("msg-1".into()) })
        }

        fn publish_campaign<'a>(
            &'a self,
            _ctx: &'a ModuleContext,
            _key: &'a IdempotencyKey,
            _req: forge_module_messaging_api::CampaignRequest,
        ) -> forge_module_messaging_api::MsgFuture<'a, String> {
            Box::pin(async {
                Err(forge_module_messaging_api::ApiError::Invalid(
                    "not supported".into(),
                ))
            })
        }

        fn notify_recipient<'a>(
            &'a self,
            _ctx: &'a ModuleContext,
            _key: &'a IdempotencyKey,
            _req: forge_module_messaging_api::RecipientNotifyRequest,
        ) -> forge_module_messaging_api::MsgFuture<'a, String> {
            Box::pin(async { Ok("msg-1".into()) })
        }
    }

    fn publisher() -> SharedPublisher {
        Arc::new(NoopPublisher)
    }

    /// `UserDirectory` double counting writes, proving a handler materializes
    /// authorization with exactly one `save`.
    #[derive(Clone, Default)]
    struct CountingUsers {
        inner: Arc<MemoryUserDirectory>,
        saves: Arc<AtomicUsize>,
    }

    type DirFuture<'a, T> =
        std::pin::Pin<Box<dyn std::future::Future<Output = forge_auth::AuthResult<T>> + Send + 'a>>;

    impl CountingUsers {
        fn saves(&self) -> usize {
            self.saves.load(Ordering::SeqCst)
        }
    }

    impl forge_auth::UserDirectory for CountingUsers {
        fn find_by_username(&self, username: &str) -> DirFuture<'_, Option<UserAccount>> {
            self.inner.find_by_username(username)
        }

        fn find_by_id(&self, id: &str) -> DirFuture<'_, Option<UserAccount>> {
            self.inner.find_by_id(id)
        }

        fn save(&self, user: UserAccount) -> DirFuture<'_, ()> {
            self.saves.fetch_add(1, Ordering::SeqCst);
            self.inner.save(user)
        }

        fn list(&self) -> DirFuture<'_, Vec<UserAccount>> {
            self.inner.list()
        }
    }

    #[tokio::test]
    async fn delete_self_is_rejected() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("alice", &["system.user.delete"])).await;
        let err = delete_user(
            actor("alice", &["system.user.delete"]),
            Path("alice".into()),
            State(users),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("self_delete"));
    }

    #[tokio::test]
    async fn delete_builtin_admin_is_rejected() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("admin", &["*"])).await;
        add_user(&*users, account("root", &["*"])).await;
        let err = delete_user(
            actor("root", &["*"]),
            Path("admin".into()),
            State(users),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("builtin_user_protected"));
    }

    #[tokio::test]
    async fn delete_last_super_admin_is_rejected() {
        let memory = MemoryCatalog::new();
        add_role(&memory, "role-admin", true, DataScope::All).await;
        let users = users();
        add_user(&*users, account("ops", &["*"])).await;
        add_user(&*users, account("alice", &["system.user.delete"])).await;
        assign(&memory, "ops", &["role-admin"]).await;
        let err = delete_user(
            actor("alice", &["system.user.delete"]),
            Path("ops".into()),
            State(users),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("last_super_admin"));
    }

    #[tokio::test]
    async fn delete_one_of_two_super_admins_succeeds() {
        let memory = MemoryCatalog::new();
        add_role(&memory, "role-admin", true, DataScope::All).await;
        let users = users();
        add_user(&*users, account("ops", &["*"])).await;
        add_user(&*users, account("boss", &["*"])).await;
        assign(&memory, "ops", &["role-admin"]).await;
        assign(&memory, "boss", &["role-admin"]).await;
        let out = delete_user(
            actor("boss", &["*"]),
            Path("ops".into()),
            State(users.clone()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["ok"], json!(true));
        let stored = users.find_by_id("ops").await.unwrap().unwrap();
        assert!(stored.deleted);
        assert_eq!(stored.status, UserStatus::Disabled);
    }

    #[tokio::test]
    async fn builtin_admin_privileged_fields_are_frozen() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("admin", &["*"])).await;

        let mut status = write("admin");
        status.status = Some("disabled".into());
        let mut roles = write("admin");
        roles.role_ids = Some(vec!["role-viewer".into()]);
        let mut dept = write("admin");
        dept.dept_id = Some("d1".into());
        let renamed = write("renamed");

        for input in [status, roles, dept, renamed] {
            let err = update_user(
                actor("root", &["*"]),
                Path("admin".into()),
                State(users.clone()),
                State(hasher()),
                State(catalog.clone()),
                State(inv()),
                State(audit()),
                State(off()),
                Json(input),
            )
            .await
            .unwrap_err();
            assert!(format!("{err:?}").contains("builtin_user_protected"));
        }
        let stored = users.find_by_id("admin").await.unwrap().unwrap();
        assert_eq!(stored.status, UserStatus::Active);
        assert_eq!(stored.username, "admin");
    }

    #[tokio::test]
    async fn disabling_the_last_super_admin_is_rejected() {
        let memory = MemoryCatalog::new();
        add_role(&memory, "role-admin", true, DataScope::All).await;
        let users = users();
        add_user(&*users, account("ops", &["*"])).await;
        assign(&memory, "ops", &["role-admin"]).await;
        let mut input = write("ops");
        input.status = Some("disabled".into());
        let err = update_user(
            actor("root", &["*"]),
            Path("ops".into()),
            State(users),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("last_super_admin"));
    }

    #[tokio::test]
    async fn demoting_the_last_super_admin_is_rejected() {
        let memory = MemoryCatalog::new();
        add_role(&memory, "role-admin", true, DataScope::All).await;
        add_role(&memory, "role-viewer", false, DataScope::SelfOnly).await;
        let users = users();
        add_user(&*users, account("ops", &["*"])).await;
        assign(&memory, "ops", &["role-admin"]).await;
        let mut input = write("ops");
        input.role_ids = Some(vec!["role-viewer".into()]);
        let err = update_user(
            actor("root", &["*"]),
            Path("ops".into()),
            State(users),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("last_super_admin"));
    }

    #[tokio::test]
    async fn role_change_materializes_permissions_and_scope_in_one_save() {
        let memory = MemoryCatalog::new();
        memory
            .save_menu(crate::catalog::MenuRecord {
                id: "orders".into(),
                title: "Orders".into(),
                menu_type: "menu".into(),
                permission: Some("orders.access".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        memory
            .save_role(RoleRecord {
                id: "r-dept".into(),
                name: "dept".into(),
                menu_ids: vec!["orders".into()],
                data_scope: DataScope::Dept,
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();

        let users = users();
        add_user(&*users, account("bob", &[])).await;
        let inv_counter = inv();
        let mut input = write("bob");
        input.role_ids = Some(vec!["r-dept".into()]);
        let out = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv_counter.clone()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["perm_version"], json!(2));
        assert_eq!(out.0["data"]["attrs"][crate::SCOPE_ATTR], json!("dept"));

        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("dept"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), None);
        // One bump for one real authorization change (not two saves).
        assert_eq!(stored.perm_version, 2);
        assert_eq!(inv_counter.revokes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn role_change_to_custom_scope_writes_sorted_depts() {
        let memory = MemoryCatalog::new();
        memory
            .save_role(RoleRecord {
                id: "r-custom".into(),
                name: "custom".into(),
                data_scope: DataScope::Custom,
                dept_ids: vec!["d2".into(), "d1".into(), "d2".into()],
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();
        let users = users();
        add_user(&*users, account("bob", &[])).await;
        let mut input = write("bob");
        input.role_ids = Some(vec!["r-custom".into()]);
        let out = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(
            out.0["data"]["attrs"][crate::SCOPE_DEPTS_ATTR],
            json!("d1,d2")
        );
        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("custom"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), Some("d1,d2"));
    }

    #[tokio::test]
    async fn profile_attr_edit_preserves_server_owned_attrs() {
        let memory = MemoryCatalog::new();
        memory
            .save_dept(crate::catalog::DeptRecord {
                id: "d1".into(),
                parent_id: None,
                name: "HQ".into(),
                sort: 0,
                status: "active".into(),
                tenant_id: None,
            })
            .await
            .unwrap();
        let users = users();
        let mut bob = account("bob", &["orders.access"]);
        bob.attrs.insert("tenant", "c1");
        bob.attrs.insert(crate::SCOPE_ATTR, "dept");
        bob.attrs.insert(crate::SCOPE_DEPTS_ATTR, "d1,d2");
        bob.attrs.insert(crate::dept_scope::DEPT_ATTR, "d1");
        bob.attrs.insert(crate::dept_scope::DEPT_SCOPE_ATTR, "d1");
        bob.attrs.insert("nickname", "old");
        add_user(&*users, bob).await;
        memory
            .set_user_extra(
                "bob".into(),
                UserProfileExtra {
                    role_ids: vec![],
                    dept_id: Some("d1".into()),
                },
            )
            .await
            .unwrap();

        let mut input = write("bob");
        input.attrs = Some(BTreeMap::from([(
            "nickname".to_string(),
            "new".to_string(),
        )]));
        let out = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["attrs"]["tenant"], json!("c1"));
        assert_eq!(out.0["data"]["attrs"]["nickname"], json!("new"));

        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.attrs.get("nickname"), Some("new"));
        assert_eq!(stored.attrs.get("tenant"), Some("c1"));
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("dept"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), Some("d1,d2"));
        assert_eq!(stored.attrs.get(crate::dept_scope::DEPT_ATTR), Some("d1"));
        assert_eq!(
            stored.attrs.get(crate::dept_scope::DEPT_SCOPE_ATTR),
            Some("d1")
        );
        // A profile edit is not an authorization change.
        assert_eq!(stored.perm_version, 1);
    }

    #[tokio::test]
    async fn client_cannot_write_materialized_scope_attrs() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("bob", &[])).await;
        let mut input = write("bob");
        input.attrs = Some(BTreeMap::from([(
            crate::SCOPE_ATTR.to_string(),
            "all".to_string(),
        )]));
        let err = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users),
            State(hasher()),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("not writable"));
    }

    #[tokio::test]
    async fn last_super_guard_does_not_fire_for_second_super_admin() {
        let memory = MemoryCatalog::new();
        add_role(&memory, "role-admin", true, DataScope::All).await;
        add_role(&memory, "role-viewer", false, DataScope::SelfOnly).await;
        let users = users();
        add_user(&*users, account("ops", &["*"])).await;
        add_user(&*users, account("boss", &["*"])).await;
        assign(&memory, "ops", &["role-admin"]).await;
        assign(&memory, "boss", &["role-admin"]).await;
        let mut input = write("ops");
        input.role_ids = Some(vec!["role-viewer".into()]);
        let out = update_user(
            actor("boss", &["*"]),
            Path("ops".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["permissions"], json!([]));
        let stored = users.find_by_id("ops").await.unwrap().unwrap();
        assert!(stored.permissions.is_empty());
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("self"));
    }

    #[tokio::test]
    async fn builtin_admin_entry_allowlist_is_frozen() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("admin", &["*"])).await;
        let mut input = write("admin");
        input.allowed_entries = Some(vec!["web".into()]);
        let err = update_user(
            actor("root", &["*"]),
            Path("admin".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("builtin_user_protected"));
        let stored = users.find_by_id("admin").await.unwrap().unwrap();
        assert_eq!(stored.allowed_entries, vec!["admin".to_string()]);
    }

    #[tokio::test]
    async fn create_user_materializes_authz_in_one_save() {
        let memory = MemoryCatalog::new();
        add_role_with_menu(&memory, "r-dept", "orders.access", DataScope::Dept, &[]).await;
        let directory = CountingUsers::default();
        let users: SharedUsers = Arc::new(directory.clone());

        let mut input = write("bob");
        input.password = Some("abcd1234".into());
        input.role_ids = Some(vec!["r-dept".into()]);
        let out = create_user(
            actor("root", &["*"]),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(publisher()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();

        assert_eq!(out.0["data"]["permissions"], json!(["orders.access"]));
        assert_eq!(out.0["data"]["attrs"][crate::SCOPE_ATTR], json!("dept"));
        assert_eq!(out.0["data"]["perm_version"], json!(1));
        // Permissions and scope land in the single create save.
        assert_eq!(directory.saves(), 1);
        let stored = users.find_by_username("bob").await.unwrap().unwrap();
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("dept"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), None);
        assert_eq!(stored.perm_version, 1);
    }

    #[tokio::test]
    async fn create_user_rejects_a_scope_beyond_the_actor() {
        let memory = MemoryCatalog::new();
        add_role_with_menu(&memory, "r-all", "orders.access", DataScope::All, &[]).await;
        let catalog: SharedCatalog = Arc::new(memory);
        let users = users();
        let mut lead = account("lead", &["system.user.create", "orders.access"]);
        lead.attrs.insert(crate::SCOPE_ATTR, "dept");
        lead.attrs.insert(crate::dept_scope::DEPT_SCOPE_ATTR, "d1");
        add_user(&*users, lead.clone()).await;

        let mut input = write("bob");
        input.password = Some("abcd1234".into());
        input.role_ids = Some(vec!["r-all".into()]);
        let err = create_user(
            actor_of(lead.clone()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(publisher()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("scope_escalation"));
        assert!(users.find_by_username("bob").await.unwrap().is_none());

        // A super administrator is not confined to its own scope.
        let mut input = write("bob");
        input.password = Some("abcd1234".into());
        input.role_ids = Some(vec!["r-all".into()]);
        let out = create_user(
            actor("root", &["*"]),
            State(users.clone()),
            State(hasher()),
            State(catalog),
            State(publisher()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["permissions"], json!(["orders.access"]));
        assert_eq!(out.0["data"]["attrs"][crate::SCOPE_ATTR], json!("all"));
    }

    #[tokio::test]
    async fn update_user_rejects_a_scope_beyond_the_actor() {
        let memory = MemoryCatalog::new();
        add_role_with_menu(&memory, "r-all", "orders.access", DataScope::All, &[]).await;
        let catalog: SharedCatalog = Arc::new(memory);
        let users = users();
        let mut lead = account("lead", &["system.user.update", "orders.access"]);
        lead.attrs.insert(crate::SCOPE_ATTR, "dept");
        lead.attrs.insert(crate::dept_scope::DEPT_SCOPE_ATTR, "d1");
        add_user(&*users, lead.clone()).await;
        add_user(&*users, account("bob", &[])).await;

        let mut input = write("bob");
        input.role_ids = Some(vec!["r-all".into()]);
        let err = update_user(
            actor_of(lead),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("scope_escalation"));
        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert!(stored.permissions.is_empty());
        assert_eq!(stored.perm_version, 1);

        // The super administrator may hand out the wider scope.
        let mut input = write("bob");
        input.role_ids = Some(vec!["r-all".into()]);
        let _ = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("all"));
    }

    #[tokio::test]
    async fn re_enabling_a_disabled_user_rematerializes_authz() {
        let memory = MemoryCatalog::new();
        add_role_with_menu(
            &memory,
            "r-custom",
            "orders.access",
            DataScope::Custom,
            &["d1"],
        )
        .await;
        let users = users();
        // Disabled while its authorization went stale (disabled accounts are
        // skipped by role/menu propagation).
        let mut bob = account("bob", &["stale.perm"]);
        bob.status = UserStatus::Disabled;
        bob.perm_version = 4;
        bob.attrs.insert(crate::SCOPE_ATTR, "self");
        add_user(&*users, bob).await;
        assign(&memory, "bob", &["r-custom"]).await;

        let inv_counter = inv();
        let mut input = write("bob");
        input.status = Some("active".into());
        let out = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv_counter.clone()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["perm_version"], json!(5));

        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.status, UserStatus::Active);
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("custom"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), Some("d1"));
        assert_eq!(stored.perm_version, 5);
        assert_eq!(inv_counter.revokes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn roles_and_attrs_in_one_payload_keep_the_new_scope() {
        let memory = MemoryCatalog::new();
        add_role_with_menu(&memory, "r-dept", "orders.access", DataScope::Dept, &[]).await;
        add_role_with_menu(
            &memory,
            "r-custom",
            "orders.access",
            DataScope::Custom,
            &["d1"],
        )
        .await;
        let users = users();
        let mut bob = account("bob", &["orders.access"]);
        bob.attrs.insert(crate::SCOPE_ATTR, "dept");
        bob.attrs.insert("nickname", "old");
        add_user(&*users, bob).await;
        assign(&memory, "bob", &["r-dept"]).await;

        // Role change and a whole-map attrs edit in the same payload: the scope
        // preserved across the attrs rebuild must be the **new** one.
        let mut input = write("bob");
        input.role_ids = Some(vec!["r-custom".into()]);
        input.attrs = Some(BTreeMap::from([(
            "nickname".to_string(),
            "new".to_string(),
        )]));
        let _ = update_user(
            actor("root", &["*"]),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(off()),
            Json(input),
        )
        .await
        .unwrap();

        let stored = users.find_by_id("bob").await.unwrap().unwrap();
        assert_eq!(stored.permissions, vec!["orders.access".to_string()]);
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("custom"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), Some("d1"));
        assert_eq!(stored.attrs.get("nickname"), Some("new"));
        assert_eq!(stored.perm_version, 2);
    }

    fn tenant_user(id: &str, permissions: &[&str], tenant: &str) -> UserAccount {
        let mut user = account(id, permissions);
        user.attrs.insert("tenant", tenant);
        user
    }

    fn tenant_actor(id: &str, permissions: &[&str], tenant: &str) -> CurrentUser {
        actor_of(tenant_user(id, permissions, tenant))
    }

    fn on() -> crate::tenant::SharedTenantScope {
        Arc::new(crate::tenant::TenantScope { required: true })
    }

    fn off() -> crate::tenant::SharedTenantScope {
        Arc::new(crate::tenant::TenantScope { required: false })
    }

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    fn usernames(body: &Value) -> Vec<String> {
        body["data"]
            .as_array()
            .expect("data array")
            .iter()
            .map(|u| u["username"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    /// The tenant filter runs **before** paging: `total` and the slice describe
    /// the actor's tenant, otherwise page 2 of a two-tenant deployment would leak
    /// foreign rows and report a deployment-wide total.
    #[tokio::test]
    async fn required_mode_lists_only_the_actor_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        for (id, tenant) in [
            ("a1", "a"),
            ("a2", "a"),
            ("a3", "a"),
            ("b1", "b"),
            ("b2", "b"),
        ] {
            add_user(&*users, tenant_user(id, &[], tenant)).await;
        }
        let out = list_users(
            tenant_actor("a1", &["system.user.access"], "a"),
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[
                ("pagination[page]", "2"),
                ("pagination[pageSize]", "1"),
            ])),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(3));
        assert_eq!(usernames(&out.0), vec!["a2"]);
    }

    /// Search stays inside the tenant: a foreign name is not even a miss, it is
    /// invisible.
    #[tokio::test]
    async fn required_mode_search_stays_inside_the_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("alice", &[], "a")).await;
        add_user(&*users, tenant_user("bob", &[], "b")).await;
        let out = list_users(
            tenant_actor("alice", &["system.user.access"], "a"),
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[("q", "bo")])),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(0));
        assert!(usernames(&out.0).is_empty());
    }

    #[tokio::test]
    async fn off_mode_lists_every_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("a1", &[], "a")).await;
        add_user(&*users, tenant_user("b1", &[], "b")).await;
        let out = list_users(
            actor("root", &["system.user.access"]),
            State(users.clone()),
            State(catalog.clone()),
            State(off()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(2));
    }

    /// Platform operators read across tenants; selecting a context scopes the list.
    #[tokio::test]
    async fn platform_admin_lists_all_or_selected_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("a1", &[], "a")).await;
        add_user(&*users, tenant_user("b1", &[], "b")).await;
        let all = list_users(
            actor("root", &["*"]),
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        assert_eq!(all.0["total"], json!(2));

        let mut scoped = actor("root", &["*"]);
        scoped
            .user
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "b");
        scoped
            .identity
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, "b");
        let only_b = list_users(
            scoped,
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap();
        assert_eq!(only_b.0["total"], json!(1));
        assert_eq!(only_b.0["data"][0]["tenant"], json!("b"));
    }

    /// An un-stamped actor cannot be isolated, so it must not act.
    #[tokio::test]
    async fn required_mode_actor_without_tenant_is_forbidden() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, account("root", &["system.user.access"])).await;
        let err = list_users(
            actor("root", &["system.user.access"]),
            State(users.clone()),
            State(catalog.clone()),
            State(on()),
            Query(params(&[])),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant_required"), "{err:?}");
    }

    #[tokio::test]
    async fn required_mode_create_stamps_the_actor_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("root", &[], "a")).await;
        let mut input = write("newbie");
        input.password = Some("abcd1234".into());
        let out = create_user(
            tenant_actor("root", &["*", "system.user.create"], "a"),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(publisher()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["attrs"]["tenant"], json!("a"));
        let stored = users.find_by_username("newbie").await.unwrap().unwrap();
        assert_eq!(stored.attrs.get("tenant"), Some("a"));
    }

    /// The tenant is server-owned: a client may not place the new account (or
    /// itself) in another tenant.
    #[tokio::test]
    async fn required_mode_create_rejects_a_foreign_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        let mut input = write("newbie");
        input.password = Some("abcd1234".into());
        input.attrs = Some(BTreeMap::from([("tenant".into(), "b".into())]));
        let err = create_user(
            tenant_actor("root", &["system.user.create"], "a"),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(publisher()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant_mismatch"), "{err:?}");
        assert!(users.find_by_username("newbie").await.unwrap().is_none());
    }

    /// Cross-tenant probing returns 404 **before** the builtin/admin guards, so
    /// the caller cannot tell that the target exists (or is special).
    #[tokio::test]
    async fn required_mode_update_cross_tenant_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("admin", &["*"], "b")).await;
        add_user(&*users, tenant_user("alice", &[], "a")).await;
        let err = update_user(
            tenant_actor("root", &["system.user.update"], "a"),
            Path("admin".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(write("admin")),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");

        // Inside the tenant the same write is an ordinary update.
        let out = update_user(
            tenant_actor("root", &["system.user.update"], "a"),
            Path("alice".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(write("alice")),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["username"], json!("alice"));
    }

    /// A stored stored dept (a row from before the required-mode flip, still
    /// NULL-tenant) must not freeze its user: only a *changed* assignment is
    /// validated, so an ordinary edit — which re-sends the stored value — still
    /// succeeds, while moving the account to any other tenant's dept does not.
    #[tokio::test]
    async fn required_mode_stored_department_does_not_block_updates() {
        let memory = MemoryCatalog::new();
        for row in [
            crate::catalog::DeptRecord {
                id: "d-stored".into(),
                parent_id: None,
                name: "stored".into(),
                sort: 0,
                status: "active".into(),
                tenant_id: None,
            },
            crate::catalog::DeptRecord {
                id: "d-b".into(),
                parent_id: None,
                name: "B".into(),
                sort: 0,
                status: "active".into(),
                tenant_id: Some("b".into()),
            },
        ] {
            memory.save_dept(row).await.unwrap();
        }
        let catalog: SharedCatalog = Arc::new(memory);
        let users = users();
        add_user(&*users, tenant_user("alice", &[], "a")).await;
        catalog
            .set_user_extra(
                "alice".into(),
                UserProfileExtra {
                    role_ids: vec![],
                    dept_id: Some("d-stored".into()),
                },
            )
            .await
            .unwrap();

        // Status-only write (no dept in the payload at all).
        let mut status_only = write("alice");
        status_only.status = Some("disabled".into());
        let out = update_user(
            tenant_actor("root", &["*"], "a"),
            Path("alice".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(status_only),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["status"], json!("disabled"));

        // A form edit re-sends the stored (unchanged) stored dept.
        let mut resend = write("alice2");
        resend.status = Some("active".into());
        resend.dept_id = Some("d-stored".into());
        let out = update_user(
            tenant_actor("root", &["*"], "a"),
            Path("alice".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(resend),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["username"], json!("alice2"));
        assert_eq!(out.0["data"]["dept_id"], json!("d-stored"));

        // A changed assignment into another tenant is still refused.
        let mut foreign = write("alice2");
        foreign.dept_id = Some("d-b".into());
        let err = update_user(
            tenant_actor("root", &["*"], "a"),
            Path("alice".into()),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
            Json(foreign),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        let extra = catalog.get_user_extra("alice".into()).await.unwrap();
        assert_eq!(extra.dept_id.as_deref(), Some("d-stored"));
    }

    #[tokio::test]
    async fn required_mode_delete_cross_tenant_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        add_user(&*users, tenant_user("admin", &["*"], "b")).await;
        let err = delete_user(
            tenant_actor("root", &["system.user.delete"], "a"),
            Path("admin".into()),
            State(users.clone()),
            State(catalog.clone()),
            State(inv()),
            State(audit()),
            State(on()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert!(!users.find_by_id("admin").await.unwrap().unwrap().deleted);
    }

    /// A password reset is a user write: it must not reach another tenant.
    #[tokio::test]
    async fn required_mode_reset_password_cross_tenant_is_not_found() {
        let users = users();
        add_user(&*users, tenant_user("bob", &[], "b")).await;
        let err = reset_password(
            tenant_actor("root", &["system.user.update"], "a"),
            Path("bob".into()),
            State(users.clone()),
            State(hasher()),
            State(inv()),
            State(publisher()),
            State(audit()),
            State(on()),
            Json(json!({ "password": "abcd1234" })),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert_eq!(
            users.find_by_id("bob").await.unwrap().unwrap().password,
            "x"
        );
    }

    /// Ruling R12: the last-super guard is **deployment-wide**, not per tenant —
    /// a tenant may lose its only super administrator while another tenant still
    /// has one.
    #[tokio::test]
    async fn last_super_guard_counts_supers_across_tenants() {
        let memory = MemoryCatalog::new();
        add_role(&memory, "role-admin", true, DataScope::All).await;
        let users = users();
        add_user(&*users, tenant_user("ops_a", &["*"], "a")).await;
        add_user(&*users, tenant_user("ops_b", &["*"], "b")).await;
        assign(&memory, "ops_a", &["role-admin"]).await;
        assign(&memory, "ops_b", &["role-admin"]).await;

        let mut input = write("ops_a");
        input.status = Some("disabled".into());
        let out = update_user(
            tenant_actor("root", &["*"], "a"),
            Path("ops_a".into()),
            State(users.clone()),
            State(hasher()),
            State(Arc::new(memory) as SharedCatalog),
            State(inv()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["status"], json!("disabled"));
    }

    /// A user may only be filed under a department of its own tenant: the dept
    /// subtree becomes the account's row scope, so a foreign id would widen it
    /// into another tenant.
    #[tokio::test]
    async fn required_mode_rejects_a_foreign_department() {
        let memory = MemoryCatalog::new();
        memory
            .save_dept(crate::catalog::DeptRecord {
                id: "d-b".into(),
                parent_id: None,
                name: "B".into(),
                sort: 0,
                status: "active".into(),
                tenant_id: Some("b".into()),
            })
            .await
            .unwrap();
        let catalog: SharedCatalog = Arc::new(memory);
        let users = users();
        let mut input = write("newbie");
        input.password = Some("abcd1234".into());
        input.dept_id = Some("d-b".into());
        let err = create_user(
            tenant_actor("root", &["system.user.create"], "a"),
            State(users.clone()),
            State(hasher()),
            State(catalog.clone()),
            State(publisher()),
            State(audit()),
            State(on()),
            Json(input),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert!(users.find_by_username("newbie").await.unwrap().is_none());
    }

    #[test]
    fn every_protected_attr_survives_a_profile_edit() {
        // The preserved list is derived from `PROTECTED_ATTR_KEYS`; without this
        // pin a hand-maintained copy could silently drop a newly protected key.
        for key in crate::PROTECTED_ATTR_KEYS {
            assert!(
                SERVER_OWNED_ATTRS.contains(key),
                "`{key}` is not client writable yet not preserved on edit"
            );
        }
    }
}
