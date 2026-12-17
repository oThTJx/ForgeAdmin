use super::*;

use crate::app_catalog::AppCatalog;
use crate::product_catalog::{
    HostedFeatures, Product, ProductCatalog, ProductRegistry, SharedProductRegistry,
};
use crate::role_product::{product_menus, tenant_menu_ceiling};
use std::time::Duration;

/// Product-catalog freshness bound of one role write (the same window every
/// other product consumer uses).
const PRODUCT_FRESHNESS: Duration = Duration::from_secs(5);

/// Identity domain a user-authored role write lands in. It decides who owns the
/// row's `product_id`: the **session** in the tenant domain, the **payload** on a
/// deployment create — never the client on an edit.
enum RoleDomain {
    Tenant,
    Deployment,
}

/// Normalized product reference: trimmed, and `None` when absent or blank.
/// One normalization for every path that reads a product id (session, payload,
/// stored row), so `" commerce.suite "` and `""` mean the same everywhere.
fn product_id_ref(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|id| !id.is_empty())
}

/// Product authority of one role write: the catalog snapshot, the applications
/// its ceilings resolve against, and the products assigned to the addressed
/// tenant (empty in the deployment domain, which is not tenant-entitled).
struct RoleProducts<'a> {
    catalog: &'a ProductCatalog,
    apps: &'a AppCatalog,
    hosted: &'a HostedFeatures,
    assigned: &'a [String],
}

/// Bind a role write to its product.
///
/// - **Tenant domain:** the session product is the only source. It must be
///   assigned to the addressed tenant and still exist in the catalog; anything
///   else fails closed with `product_not_assigned` (the write would land in a
///   product context its tenant does not hold).
/// - **Deployment domain:** the product must be named (`product_required`) and
///   exist in the catalog (`product_unknown`).
fn bind_role_product<'a>(
    domain: &RoleDomain,
    product: Option<&str>,
    catalog: &'a ProductCatalog,
    assigned: &[String],
) -> Result<&'a Product, WebError> {
    let id = product_id_ref(product);
    match domain {
        RoleDomain::Tenant => {
            let id = id.ok_or_else(|| WebError::Forbidden("product_required".into()))?;
            let product = catalog
                .get(id)
                .ok_or_else(|| WebError::Forbidden("product_not_assigned".into()))?;
            if !assigned.iter().any(|assigned| assigned == id) {
                return Err(WebError::Forbidden("product_not_assigned".into()));
            }
            Ok(product)
        }
        RoleDomain::Deployment => {
            let id = id.ok_or_else(|| WebError::BadRequest("product_required".into()))?;
            catalog
                .get(id)
                .ok_or_else(|| WebError::BadRequest("product_unknown".into()))
        }
    }
}

/// Menu ceiling a role write of `domain` must stay inside.
///
/// One policy, no second copy: the full [`product_menus`] ceiling in the
/// deployment domain, [`tenant_menu_ceiling`] of it in the tenant domain — the
/// exact derivation the product sync materializes into the product's system
/// roles. A hand-written role can therefore never out-grow the system role of
/// its own product.
fn role_menu_ceiling(
    domain: &RoleDomain,
    product: &Product,
    products: &RoleProducts<'_>,
    menus: &[MenuRecord],
) -> Vec<String> {
    let ceiling = product_menus(product, products.apps, products.hosted, menus);
    match domain {
        RoleDomain::Deployment => ceiling,
        RoleDomain::Tenant => tenant_menu_ceiling(&ceiling),
    }
}

/// Every granted node must sit inside `ceiling` (`role_menu_out_of_product`).
fn ensure_menu_ceiling(menu_ids: &[String], ceiling: &[String]) -> Result<(), WebError> {
    let ceiling: BTreeSet<&str> = ceiling.iter().map(String::as_str).collect();
    if menu_ids.iter().any(|id| !ceiling.contains(id.as_str())) {
        return Err(WebError::BadRequest("role_menu_out_of_product".into()));
    }
    Ok(())
}

/// Domain rule of one role write: bind the product, then prove the grants fit
/// its ceiling. Returns the **server-owned** `product_id` of the row.
///
/// `requested` is what the domain says the product is: the session product
/// (tenant), the payload (deployment create) or the stored row (every edit).
fn validate_role_product(
    domain: &RoleDomain,
    requested: Option<&str>,
    products: &RoleProducts<'_>,
    menus: &[MenuRecord],
    menu_ids: &[String],
) -> Result<String, WebError> {
    let product = bind_role_product(domain, requested, products.catalog, products.assigned)?;
    ensure_menu_ceiling(
        menu_ids,
        &role_menu_ceiling(domain, product, products, menus),
    )?;
    Ok(product.id.clone())
}

/// Server-owned `system` flag of a **user-authored** role write.
///
/// `system` marks a role **derived** from a product definition:
/// [`crate::role_product::sync_product_system_roles`] recomputes its menu ceiling
/// on every product save, and product delete removes it. It is therefore not a
/// client-writable column — a payload that claims it would turn an operator role
/// into something the clamp silently rewrites, and into something the delete
/// cascade silently takes away. Every user-authored write forces it off; the
/// flag is never read as a permission boundary, it is only *derived* from the
/// product.
///
/// A stored row with `system` set is not user-authored: it is a derivation, and
/// the write is rejected instead of being detached from its product (the next
/// product save would overwrite the edit anyway). The whole row is read-only —
/// edit and delete share the one `system_role_immutable` code.
///
/// `product_id` is server-owned too, but not here: the caller stamps the value
/// [`validate_role_product`] resolved (session product, payload on a deployment
/// create, stored provenance on an edit), so a payload value never survives.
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

/// Deployment role ownership: a non-super creator must already hold a
/// deployment role of the target product (role-productization design §6).
///
/// "Only grant what you hold" is the console's existing rule
/// (`validate_role_grants`), applied one level up: a product license is a
/// deployment role, so authoring a role *of* a product needs the product's
/// deployment role in the actor's own platform membership. [`role_product_ids`]
/// is the one resolver of that fact (active membership, active roles,
/// `product_id` union) — a deployment operator holding `sys:A` may author roles
/// of `A` and is refused `product_not_granted` for `B`.
///
/// The super administrator keeps catalogue-wide authority (the flag is the
/// deployment root, ADR-031), so it is waved through without a membership read.
///
/// [`role_product_ids`]: crate::role_product::role_product_ids
async fn require_deployment_product_grant(
    user: &CurrentUser,
    catalog: &dyn crate::catalog::CatalogStore,
    product_id: &str,
) -> Result<(), WebError> {
    if user.user.is_super_admin {
        return Ok(());
    }
    let held = crate::role_product::role_product_ids(catalog, &user.user.id, None)
        .await
        .map_err(WebError::Internal)?;
    if !held.contains(product_id) {
        return Err(WebError::Forbidden("product_not_granted".into()));
    }
    Ok(())
}

/// Deployment-console role write (platform domain): no tenant, product-bound.
///
/// `product_id` is `Some(product)` on the row: a create binds the payload's
/// product (the deployment console names one), an edit keeps the stored
/// provenance — the payload value is ignored, so a role never changes product
/// under an edit — and revalidates its menus against that product's ceiling.
///
/// Both paths then prove **ownership** of the resolved product
/// ([`require_deployment_product_grant`]): a deployment operator authors roles
/// only of a product it holds a deployment role for.
async fn save_platform_role(
    user: &CurrentUser,
    catalog: &dyn crate::catalog::CatalogStore,
    published: &[String],
    audit: &SharedAudit,
    products: &ProductRegistry,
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
    role.source_template_id = None;
    // A payload may claim `system`; the row's derivation is not something the
    // console gets to write.
    clamp_user_authored_role(&mut role, before.as_ref())?;
    role.dept_ids.clear();
    role.updated_at = forge_auth::unix_now();
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    // Product: the payload on create, the row's provenance on edit.
    let requested = match before.as_ref() {
        Some(previous) => previous.product_id.as_deref(),
        None => role.product_id.as_deref(),
    };
    // The deployment domain is not tenant-entitled: no assignment set applies.
    let snapshot = products.snapshot();
    let product_scope = RoleProducts {
        catalog: snapshot.as_ref(),
        apps: products.apps(),
        hosted: products.hosted(),
        assigned: &[],
    };
    role.product_id = Some(validate_role_product(
        &RoleDomain::Deployment,
        requested,
        &product_scope,
        &menus,
        &role.menu_ids,
    )?);
    require_deployment_product_grant(user, catalog, role.product_id.as_deref().unwrap_or_default())
        .await?;
    let taken = catalog
        .list_platform_roles()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .any(|existing| existing.name == role.name && existing.id != role.id);
    if taken {
        return Err(WebError::Conflict("role.name.duplicate".into()));
    }
    validate_role_grants(&user.user.permissions, published, &menus, &role.menu_ids)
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
        before.as_ref().and_then(|row| serde_json::to_value(row).ok()),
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
            .filter(|dept| dept.tenant_id.as_deref() == Some(tenant_id))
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
    // Domain / tenant / provenance are server-owned: a new role is always a
    // tenant role of the addressed tenant (deployment roles are written by the
    // platform-domain path, if ever) and is never a live template binding.
    role.scope = crate::catalog::RoleScope::Tenant;
    role.tenant_id = Some(tenant_id.clone());
    role.source_template_id = None;
    // A console payload cannot mint a role the product clamp or the product
    // delete cascade treats as derived.
    clamp_user_authored_role(&mut role, None)?;
    role.created_at = forge_auth::unix_now();
    role.updated_at = role.created_at;
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    crate::platform_only_menus::validate_tenant_menu_grants(&role.menu_ids)
        .map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    // A tenant role belongs to the session product — the server owns the column,
    // and the tenant must hold that product. Any payload `product_id` is dropped
    // here, never validated and never persisted.
    let assigned = catalog
        .list_tenant_products(tenant_id.clone())
        .await
        .map_err(WebError::Internal)?;
    let snapshot = products.snapshot();
    let product_scope = RoleProducts {
        catalog: snapshot.as_ref(),
        apps: products.apps(),
        hosted: products.hosted(),
        assigned: &assigned,
    };
    role.product_id = Some(validate_role_product(
        &RoleDomain::Tenant,
        product_id_ref(user.product_id.as_deref()),
        &product_scope,
        &menus,
        &role.menu_ids,
    )?);
    assert_role_name_free(&*catalog, &tenant_id, &role.name, None).await?;
    validate_role_grants(
        &user.user.permissions,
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
    // Provenance survives the edit; a role is never re-bound to a template.
    role.source_template_id = before.source_template_id.clone();
    // `system` comes from the stored row, never from the payload.
    clamp_user_authored_role(&mut role, Some(&before))?;
    // `product_id` is the row's provenance: a role belongs to the product it was
    // created in, and the console only edits roles of its own product context.
    // The payload value is ignored either way.
    let stored_product = product_id_ref(before.product_id.as_deref());
    let session_product = product_id_ref(user.product_id.as_deref())
        .ok_or_else(|| WebError::Forbidden("product_required".into()))?;
    if stored_product != Some(session_product) {
        return Err(WebError::Forbidden("product_not_assigned".into()));
    }
    role.created_at = before.created_at;
    role.updated_at = forge_auth::unix_now();
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    crate::platform_only_menus::validate_tenant_menu_grants(&role.menu_ids)
        .map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    // Our own provenance is revalidated too: a tenant unassigned from the
    // product can no longer edit the roles it still carries.
    let assigned = catalog
        .list_tenant_products(tenant_id.clone())
        .await
        .map_err(WebError::Internal)?;
    let snapshot = products.snapshot();
    let product_scope = RoleProducts {
        catalog: snapshot.as_ref(),
        apps: products.apps(),
        hosted: products.hosted(),
        assigned: &assigned,
    };
    // The canonical product id the catalog resolved is what the row keeps.
    role.product_id = Some(validate_role_product(
        &RoleDomain::Tenant,
        stored_product,
        &product_scope,
        &menus,
        &role.menu_ids,
    )?);
    assert_role_name_free(&*catalog, &tenant_id, &role.name, Some(&before.id)).await?;
    validate_role_grants(
        &user.user.permissions,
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
        // A product-derived role is recomputed from its product definition, so a
        // delete would be undone by the next product save (and the tenant loses
        // the role in the meantime): the row is read-only.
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
    // Same rule as the deployment branch: a derived system role is rewritten by
    // the product sync, so it is not deletable through the console.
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

//    role templates (platform blueprints)

pub(crate) async fn list_role_templates(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    require_platform_admin(&user, &scope)?;
    let mut templates = catalog
        .list_role_templates()
        .await
        .map_err(WebError::Internal)?;
    templates.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    let total = templates.len();
    Ok(Json(json!({ "data": templates, "total": total })))
}

/// Template shape: like a role, but with no tenant and no status.
fn validate_template_shape(template: &RoleTemplateRecord) -> Result<(), String> {
    if template.name.trim().is_empty() {
        return Err("template.name.required".into());
    }
    if template.name.chars().count() > 64 {
        return Err("template.name.too_long".into());
    }
    if template.sort < 0 {
        return Err("template.sort.invalid".into());
    }
    if template.data_scope == DataScope::Custom && template.dept_ids.is_empty() {
        return Err("template.scope_depts.required".into());
    }
    if template.data_scope != DataScope::Custom && !template.dept_ids.is_empty() {
        return Err("template.scope_depts.unexpected".into());
    }
    Ok(())
}

pub(crate) async fn save_role_template(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut template): Json<RoleTemplateRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    require_platform_admin(&user, &scope)?;
    if !template.id.is_empty() {
        return Err(WebError::BadRequest("client_id_forbidden".into()));
    }
    template.id = Uuid::new_v4().to_string();
    template.created_at = forge_auth::unix_now();
    template.updated_at = template.created_at;
    validate_template_shape(&template).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    validate_role_grants(
        &user.user.permissions,
        published.as_slice(),
        &menus,
        &template.menu_ids,
    )
    .map_err(WebError::Forbidden)?;
    catalog
        .save_role_template(template.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.role_templates",
        Some(&template.id),
        "create",
        None,
        serde_json::to_value(&template).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": template })))
}

pub(crate) async fn save_role_template_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut template): Json<RoleTemplateRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    require_platform_admin(&user, &scope)?;
    let before = catalog
        .get_role_template(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    template.id = id;
    template.created_at = before.created_at;
    template.updated_at = forge_auth::unix_now();
    validate_template_shape(&template).map_err(WebError::BadRequest)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    validate_role_grants(
        &user.user.permissions,
        published.as_slice(),
        &menus,
        &template.menu_ids,
    )
    .map_err(WebError::Forbidden)?;
    catalog
        .save_role_template(template.clone())
        .await
        .map_err(WebError::Internal)?;
    // Deliberately no holder resync: a blueprint edit never rewrites an existing
    // tenant's cloned roles (ADR-031 §4.1).
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.role_templates",
        Some(&template.id),
        "update",
        serde_json::to_value(&before).ok(),
        serde_json::to_value(&template).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": template })))
}

pub(crate) async fn delete_role_template(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.delete")?;
    require_platform_admin(&user, &scope)?;
    let before = catalog
        .get_role_template(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    catalog
        .delete_role_template(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.role_templates",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// The product rule of a role write, covered directly (no HTTP, no store).
#[cfg(test)]
mod product_rule_tests {
    use super::super::role_route_tests::menu;
    use super::*;
    use crate::app_catalog::AppCatalog;
    use crate::product_catalog::{ProductMenuMode, ProductMenuScope};
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};

    fn apps() -> AppCatalog {
        let descriptors =
            vec![ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App)];
        let surfaces = vec![(
            "forge.module.mall".to_string(),
            ApplicationSurface {
                title: "Mall".into(),
                title_i18n: Default::default(),
                icon: None,
                sort: 1,
                home_path: "/mall".into(),
                includes: ShellIncludes::default(),
            },
        )];
        AppCatalog::build(&descriptors, &surfaces).expect("apps")
    }

    fn product(id: &str, menu_ids: &[&str]) -> Product {
        Product {
            id: id.into(),
            title: id.into(),
            apps: vec!["forge.app.mall".into()],
            menu_mode: ProductMenuMode::Explicit,
            menu_scope: vec![ProductMenuScope {
                app_key: "forge.app.mall".into(),
                menu_ids: menu_ids.iter().map(|id| (*id).to_string()).collect(),
            }],
            ..Default::default()
        }
    }

    fn catalog() -> ProductCatalog {
        ProductCatalog::build(
            vec![
                product(
                    "commerce.suite",
                    &["orders", "orders.create", "system.tenants"],
                ),
                product("content.suite", &["cms.page"]),
            ],
            &apps(),
        )
        .expect("products")
    }

    fn code<T>(result: Result<T, WebError>) -> String {
        match result.err().expect("expected an error") {
            WebError::Forbidden(code) | WebError::BadRequest(code) => code,
            other => panic!("unexpected error: {other:?}"),
        }
    }

    /// Tenant domain: the session is the only product source, and it must be
    /// assigned to the tenant.
    #[test]
    fn tenant_binding_needs_an_assigned_session_product() {
        let catalog = catalog();
        let assigned = vec!["commerce.suite".to_string()];
        assert_eq!(
            code(bind_role_product(
                &RoleDomain::Tenant,
                None,
                &catalog,
                &assigned
            )),
            "product_required"
        );
        assert_eq!(
            code(bind_role_product(
                &RoleDomain::Tenant,
                Some("content.suite"),
                &catalog,
                &assigned
            )),
            "product_not_assigned"
        );
        assert_eq!(
            code(bind_role_product(
                &RoleDomain::Tenant,
                Some("ghost.product"),
                &catalog,
                &assigned
            )),
            "product_not_assigned"
        );
        let bound = bind_role_product(
            &RoleDomain::Tenant,
            Some(" commerce.suite "),
            &catalog,
            &assigned,
        )
        .expect("assigned");
        assert_eq!(bound.id, "commerce.suite");
    }

    /// Deployment domain: the payload must name a catalog product.
    #[test]
    fn deployment_binding_needs_a_catalog_product() {
        let catalog = catalog();
        let none: Vec<String> = Vec::new();
        assert_eq!(
            code(bind_role_product(
                &RoleDomain::Deployment,
                None,
                &catalog,
                &none
            )),
            "product_required"
        );
        assert_eq!(
            code(bind_role_product(
                &RoleDomain::Deployment,
                Some("ghost.product"),
                &catalog,
                &none
            )),
            "product_unknown"
        );
        assert!(bind_role_product(
            &RoleDomain::Deployment,
            Some("content.suite"),
            &catalog,
            &none
        )
        .is_ok());
    }

    /// Menus must sit inside the product ceiling; the tenant ceiling is the
    /// product ceiling minus the platform-only nodes.
    #[test]
    fn ceiling_is_the_product_ceiling_narrowed_for_tenants() {
        let catalog = catalog();
        let apps = apps();
        let hosted = HostedFeatures::default();
        let menus = vec![
            menu("orders", None),
            menu("orders.create", None),
            menu("system.tenants", None),
        ];
        let product = catalog.get("commerce.suite").expect("product");
        let scope = RoleProducts {
            catalog: &catalog,
            apps: &apps,
            hosted: &hosted,
            assigned: &[],
        };
        let deployment = role_menu_ceiling(&RoleDomain::Deployment, product, &scope, &menus);
        assert_eq!(
            deployment,
            vec!["orders", "orders.create", "system.tenants"]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        );
        let tenant = role_menu_ceiling(&RoleDomain::Tenant, product, &scope, &menus);
        assert_eq!(
            tenant,
            vec!["orders", "orders.create"]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        );
        assert!(ensure_menu_ceiling(&["orders".into()], &tenant).is_ok());
        assert_eq!(
            code(ensure_menu_ceiling(&["system.tenants".into()], &tenant)),
            "role_menu_out_of_product"
        );
        assert!(ensure_menu_ceiling(&["system.tenants".into()], &deployment).is_ok());
        assert_eq!(
            code(ensure_menu_ceiling(&["cms.page".into()], &deployment)),
            "role_menu_out_of_product"
        );
        // One entry point: binds the product and proves the grants in one step.
        let assigned = vec!["commerce.suite".to_string()];
        let scope = RoleProducts {
            catalog: &catalog,
            apps: &apps,
            hosted: &hosted,
            assigned: &assigned,
        };
        assert_eq!(
            validate_role_product(
                &RoleDomain::Tenant,
                Some("commerce.suite"),
                &scope,
                &menus,
                &["orders".to_string()]
            )
            .expect("within ceiling"),
            "commerce.suite"
        );
        assert_eq!(
            code(validate_role_product(
                &RoleDomain::Tenant,
                Some("commerce.suite"),
                &scope,
                &menus,
                &["cms.page".to_string()]
            )),
            "role_menu_out_of_product"
        );
    }
}
