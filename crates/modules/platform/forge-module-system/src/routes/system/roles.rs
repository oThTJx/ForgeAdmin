use super::*;

use crate::product_catalog::{ProductCatalog, ProductRegistry, SharedProductRegistry};
use crate::tenant_rbac::{ceiling, effective_menus, ShellScope};
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

/// Product-catalog freshness bound of one role write (the same window every
/// other product consumer uses).
const PRODUCT_FRESHNESS: Duration = Duration::from_secs(5);

/// Ceiling of a tenant-domain role: base plus the capability pages of every
/// product currently assigned to the tenant.
async fn tenant_role_ceiling(
    catalog: &dyn crate::catalog::CatalogStore,
    snapshot: &ProductCatalog,
    tenant_id: &str,
    menus: &[MenuRecord],
) -> Result<BTreeSet<String>, WebError> {
    let assigned = catalog
        .list_tenant_products(tenant_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    let mut out = ceiling(ShellScope::TenantBase, menus, &[]);
    for product_id in assigned {
        if let Some(product) = snapshot.get(&product_id) {
            out.extend(ceiling(
                ShellScope::Product,
                menus,
                &product.capability_menu_ids,
            ));
        }
    }
    Ok(out)
}

fn ensure_menu_ceiling(menu_ids: &[String], ceiling: &BTreeSet<String>) -> Result<(), WebError> {
    if menu_ids.iter().any(|id| !ceiling.contains(id)) {
        return Err(WebError::BadRequest("role_menu_out_of_product".into()));
    }
    Ok(())
}

/// Server-owned `system` flag of a **user-authored** role write.
///
/// `system` marks a server-managed role (built-in Owner or seeded template). It
/// is not a client-writable column: every user-authored write forces it off.
///
/// A stored row with `system` set is not user-authored: it is a derivation, and
/// the write is rejected instead of being detached from its product (the next
/// product save would overwrite the edit anyway). The whole row is read-only —
/// edit and delete share the one `system_role_immutable` code.
fn clamp_user_authored_role(
    role: &mut RoleRecord,
    before: Option<&RoleRecord>,
) -> Result<(), WebError> {
    if before.is_some_and(|stored| stored.system) {
        return Err(WebError::Forbidden("system_role_immutable".into()));
    }
    role.system = false;
    Ok(())
}

/// Control-shell ceiling for deployment roles: `expand(base) ∪ expand(control)`.
fn deployment_menu_ceiling(menus: &[MenuRecord]) -> BTreeSet<String> {
    ceiling(ShellScope::Control, menus, &[])
}

/// Deployment grants must sit inside the control ceiling and never include
/// `capability` surface menus (design §5.1).
fn ensure_deployment_menu_grants(
    menu_ids: &[String],
    menus: &[MenuRecord],
) -> Result<(), WebError> {
    let by_id: HashMap<&str, &MenuRecord> =
        menus.iter().map(|menu| (menu.id.as_str(), menu)).collect();
    let allowed = deployment_menu_ceiling(menus);
    for id in menu_ids {
        let Some(menu) = by_id.get(id.as_str()) else {
            return Err(WebError::BadRequest(format!("unknown menu node: {id}")));
        };
        if menu.surface == crate::MenuSurface::Capability {
            return Err(WebError::BadRequest(
                "deployment_role_capability_forbidden".into(),
            ));
        }
        if !allowed.contains(id) {
            return Err(WebError::BadRequest(
                "deployment_role_menu_out_of_ceiling".into(),
            ));
        }
    }
    Ok(())
}

/// Non-super deployment operators may only grant menus inside their own
/// control-shell `effective_menus` (design §5.1).
pub(crate) async fn ensure_actor_deployment_menu_subset(
    user: &CurrentUser,
    catalog: &dyn crate::catalog::CatalogStore,
    menus: &[MenuRecord],
    menu_ids: &[String],
) -> Result<(), WebError> {
    if user.user.is_super_admin {
        return Ok(());
    }
    let ceiling = deployment_menu_ceiling(menus);
    let membership = catalog
        .get_platform_membership(user.user.id.clone())
        .await
        .map_err(WebError::Internal)?;
    let mut raw: Vec<String> = Vec::new();
    if let Some(membership) = membership {
        for role_id in &membership.role_ids {
            if let Some(role) = catalog
                .get_platform_role(role_id.clone())
                .await
                .map_err(WebError::Internal)?
            {
                raw.extend(role.menu_ids);
            }
        }
    }
    let effective = effective_menus(&raw, false, &ceiling);
    if menu_ids.iter().any(|id| !effective.contains(id)) {
        return Err(WebError::BadRequest(
            "deployment_role_grant_beyond_actor".into(),
        ));
    }
    Ok(())
}

/// Deployment-console role write (platform domain): no tenant, no product.
///
/// Ceiling = `expand(base) ∪ expand(control)`; capability menus are refused;
/// non-super grants must ⊆ the actor's own effective menus (design §5.1).
async fn save_platform_role(
    user: &CurrentUser,
    catalog: &dyn crate::catalog::CatalogStore,
    published: &[String],
    audit: &SharedAudit,
    _products: &ProductRegistry,
    mut role: RoleRecord,
    before: Option<RoleRecord>,
) -> Result<RoleRecord, WebError> {
    let action = if before.is_some() { "update" } else { "create" };
    match before.as_ref() {
        None => {
            if !role.id.is_empty() {
                return Err(WebError::BadRequest("client_id_forbidden".into()));
            }
            role.id = Uuid::new_v4().to_string();
            role.created_at = forge_auth::unix_now();
        }
        Some(previous) => {
            role.id = previous.id.clone();
            role.created_at = previous.created_at;
        }
    }
    role.scope = crate::catalog::RoleScope::Deployment;
    role.tenant_id = None;
    // A payload may claim `system`; the row's derivation is not something the
    // console gets to write.
    clamp_user_authored_role(&mut role, before.as_ref())?;
    role.dept_ids.clear();
    role.updated_at = forge_auth::unix_now();
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    ensure_deployment_menu_grants(&role.menu_ids, &menus)?;
    ensure_actor_deployment_menu_subset(user, catalog, &menus, &role.menu_ids).await?;
    // Dual-write: stable codes for this menu set (menu ids stay authoritative
    // during the migration, so behaviour does not change yet).
    role.permission_codes =
        crate::permission_catalog::permission_codes_for_menus(&role.menu_ids, &menus);
    let taken = catalog
        .list_platform_roles()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .any(|existing| existing.name == role.name && existing.id != role.id);
    if taken {
        return Err(WebError::Conflict("role.name.duplicate".into()));
    }
    validate_role_grants(user.permission_codes(), published, &menus, &role.menu_ids)
        .map_err(WebError::Forbidden)?;
    catalog
        .save_role(role.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &**audit,
        Some(&user.user.id),
        "system.roles",
        Some(&role.id),
        action,
        before
            .as_ref()
            .and_then(|row| serde_json::to_value(row).ok()),
        serde_json::to_value(&role).ok(),
    )
    .await?;
    Ok(role)
}

pub(crate) async fn list_roles(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let access = actor_access(&user, &scope)?;
    // Tenant actors only ever see their own roles; a platform operator with a
    // selected tenant context sees that tenant, and only an unscoped platform
    // operator (Global) sees the deployment-wide listing.
    let mut roles = match access_filter(access.as_ref()) {
        Some(tenant) => catalog
            .list_roles(tenant.to_string())
            .await
            .map_err(WebError::Internal)?,
        None => catalog
            .list_platform_roles()
            .await
            .map_err(WebError::Internal)?,
    };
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

/// Role the actor is addressing: the requested tenant (platform operator) or
/// the actor's own tenant. A tenant actor may never address another tenant.
fn role_tenant(user: &CurrentUser, scope: &crate::tenant::TenantScope) -> Result<String, WebError> {
    let access = actor_access(user, scope)?;
    access_filter(access.as_ref())
        .map(str::to_string)
        // Global platform operator without a tenant context: role writes still
        // need a concrete tenant, so the request must name one.
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))
}

/// Departments a custom role scope may name: only real departments of the role's
/// own tenant (ADR-031 §4.1).
pub(crate) async fn validate_role_scope(
    user: &CurrentUser,
    tenant_id: &str,
    role: &RoleRecord,
    catalog: &dyn crate::catalog::CatalogStore,
) -> Result<(), WebError> {
    if !role.dept_ids.is_empty() {
        let known: BTreeSet<String> = catalog
            .list_depts()
            .await
            .map_err(WebError::Internal)?
            .into_iter()
            .filter(|dept| {
                dept.data_scope == crate::catalog::RoleScope::Tenant
                    && dept.tenant_id.as_deref() == Some(tenant_id)
            })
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
        user.permission_codes(),
        &user.user.attrs,
        role.data_scope,
        &role.dept_ids,
    )
    .map_err(WebError::Forbidden)
}

/// A tenant role name is unique inside its tenant.
async fn assert_role_name_free(
    catalog: &dyn crate::catalog::CatalogStore,
    tenant_id: &str,
    name: &str,
    except_id: Option<&str>,
) -> Result<(), WebError> {
    let taken = catalog
        .list_roles(tenant_id.to_string())
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .any(|role| role.name == name && Some(role.id.as_str()) != except_id);
    if taken {
        return Err(WebError::Conflict("role.name.duplicate".into()));
    }
    Ok(())
}

pub(crate) async fn save_role(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(published): State<SharedPermissionCodes>,
    State(products): State<SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    products
        .ensure_fresh(PRODUCT_FRESHNESS)
        .await
        .map_err(WebError::Internal)?;
    if crate::tenant::is_platform_domain_actor(&user) {
        let role = save_platform_role(
            &user,
            catalog.as_ref(),
            published.as_slice(),
            &audit,
            products.as_ref(),
            role,
            None,
        )
        .await?;
        return Ok(Json(json!({ "data": role })));
    }
    let tenant_id = role_tenant(&user, &scope)?;
    if !role.id.is_empty() {
        return Err(WebError::BadRequest("client_id_forbidden".into()));
    }
    role.id = Uuid::new_v4().to_string();
    // Domain / tenant are server-owned: a new role is always a tenant role of
    // the addressed tenant (deployment roles are written by the
    // platform-domain path, if ever).
    role.scope = crate::catalog::RoleScope::Tenant;
    role.tenant_id = Some(tenant_id.clone());
    // A console payload cannot mint a role the product clamp or the product
    // delete cascade treats as derived.
    clamp_user_authored_role(&mut role, None)?;
    role.created_at = forge_auth::unix_now();
    role.updated_at = role.created_at;
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    crate::platform_only_menus::validate_tenant_menu_grants(&menus, &role.menu_ids)
        .map_err(WebError::BadRequest)?;
    role.permission_codes =
        crate::permission_catalog::permission_codes_for_menus(&role.menu_ids, &menus);
    let snapshot = products.snapshot();
    let ceiling =
        tenant_role_ceiling(catalog.as_ref(), snapshot.as_ref(), &tenant_id, &menus).await?;
    ensure_menu_ceiling(&role.menu_ids, &ceiling)?;
    assert_role_name_free(&*catalog, &tenant_id, &role.name, None).await?;
    validate_role_grants(
        user.permission_codes(),
        published.as_slice(),
        &menus,
        &role.menu_ids,
    )
    .map_err(WebError::Forbidden)?;
    validate_role_scope(&user, &tenant_id, &role, &*catalog).await?;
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

pub(crate) async fn save_role_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(published): State<SharedPermissionCodes>,
    State(products): State<SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    products
        .ensure_fresh(PRODUCT_FRESHNESS)
        .await
        .map_err(WebError::Internal)?;
    if crate::tenant::is_platform_domain_actor(&user) {
        let before = catalog
            .get_platform_role(id.clone())
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        let resync = before.status != role.status
            || before.menu_ids != role.menu_ids
            || before.data_scope != role.data_scope;
        let role = save_platform_role(
            &user,
            catalog.as_ref(),
            published.as_slice(),
            &audit,
            products.as_ref(),
            role,
            Some(before),
        )
        .await?;
        if resync {
            crate::authz_sync::resync_platform_role_holders(
                catalog.as_ref(),
                users.as_ref(),
                inv.as_ref(),
                &role.id,
            )
            .await
            .map_err(WebError::Internal)?;
        }
        return Ok(Json(json!({ "data": role })));
    }
    let tenant_id = role_tenant(&user, &scope)?;
    // PUT only updates: authorization runs first, so an unauthorized caller
    // cannot probe which ids exist.
    let before = catalog
        .get_role(tenant_id.clone(), id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    role.id = id;
    role.scope = crate::catalog::RoleScope::Tenant;
    role.tenant_id = Some(tenant_id.clone());
    // `system` comes from the stored row, never from the payload.
    clamp_user_authored_role(&mut role, Some(&before))?;
    if crate::owner::is_owner_role_id(&tenant_id, &before.id) {
        return Err(WebError::Forbidden("owner_role_immutable".into()));
    }
    role.created_at = before.created_at;
    role.updated_at = forge_auth::unix_now();
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    crate::platform_only_menus::validate_tenant_menu_grants(&menus, &role.menu_ids)
        .map_err(WebError::BadRequest)?;
    role.permission_codes =
        crate::permission_catalog::permission_codes_for_menus(&role.menu_ids, &menus);
    let snapshot = products.snapshot();
    let ceiling =
        tenant_role_ceiling(catalog.as_ref(), snapshot.as_ref(), &tenant_id, &menus).await?;
    ensure_menu_ceiling(&role.menu_ids, &ceiling)?;
    assert_role_name_free(&*catalog, &tenant_id, &role.name, Some(&before.id)).await?;
    validate_role_grants(
        user.permission_codes(),
        published.as_slice(),
        &menus,
        &role.menu_ids,
    )
    .map_err(WebError::Forbidden)?;
    validate_role_scope(&user, &tenant_id, &role, &*catalog).await?;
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
        resync_role_holders(&*catalog, &*users, &*inv, &tenant_id, &role.id)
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

pub(crate) async fn delete_role(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.delete")?;
    if crate::tenant::is_platform_domain_actor(&user) {
        let before = catalog
            .get_platform_role(id.clone())
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        // A server-managed role row is read-only through the console.
        if before.system {
            return Err(WebError::Forbidden("system_role_immutable".into()));
        }
        crate::authz_sync::resync_platform_role_holders_after_removal(
            catalog.as_ref(),
            users.as_ref(),
            inv.as_ref(),
            &id,
        )
        .await
        .map_err(WebError::Internal)?;
        catalog
            .delete_platform_role(id.clone())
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
        return Ok(Json(json!({ "ok": true })));
    }
    let tenant_id = role_tenant(&user, &scope)?;
    let before = catalog
        .get_role(tenant_id.clone(), id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if crate::owner::is_owner_role_id(&tenant_id, &before.id) {
        return Err(WebError::Forbidden("owner_role_immutable".into()));
    }
    if before.system {
        return Err(WebError::Forbidden("system_role_immutable".into()));
    }
    // Strip the role from memberships and re-materialize their authorization
    // before deleting the row, so no session keeps permissions of a deleted role.
    crate::authz_sync::delete_role_with_holders(
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        &tenant_id,
        &id,
    )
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
