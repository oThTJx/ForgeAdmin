use super::*;


/// Server-owned product columns of a **user-authored** role write.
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
/// `product_id` is server-owned for the same reason. No role write route carries
/// a session product context yet, so a user-authored role is created outside
/// every product (`None`) and an edit keeps the stored value — the row's
/// provenance, which is what keeps a clamped business role inside its product.
/// Task 7 assigns `product_id` from the session product on create; until then a
/// client-supplied `product_id` is simply dropped, never validated and never
/// persisted (so an unknown id cannot be planted either).
///
/// A stored row with `system` set is not user-authored: it is a derivation, and
/// the write is rejected instead of being detached from its product (the next
/// product save would overwrite the edit anyway). The whole row is read-only —
/// edit and delete share the one `system_role_immutable` code, next to
/// `builtin_role_immutable` for the wildcard rows.
fn clamp_user_authored_role(
    role: &mut RoleRecord,
    before: Option<&RoleRecord>,
) -> Result<(), WebError> {
    if before.is_some_and(|stored| stored.system) {
        return Err(WebError::Forbidden("system_role_immutable".into()));
    }
    role.system = false;
    role.product_id = before.and_then(|stored| stored.product_id.clone());
    Ok(())
}

/// Deployment-console role write (platform domain): no tenant, never builtin.
async fn save_platform_role(
    user: &CurrentUser,
    catalog: &dyn crate::catalog::CatalogStore,
    published: &[String],
    audit: &SharedAudit,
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
    role.builtin = false;
    // A payload may claim `system` / `product_id`; the row's derivation is not
    // something the console gets to write.
    clamp_user_authored_role(&mut role, before.as_ref())?;
    role.dept_ids.clear();
    role.updated_at = forge_auth::unix_now();
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    let taken = catalog
        .list_platform_roles()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .any(|existing| existing.name == role.name && existing.id != role.id);
    if taken {
        return Err(WebError::Conflict("role.name.duplicate".into()));
    }
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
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
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    if crate::tenant::is_platform_domain_actor(&user) {
        let role = save_platform_role(
            &user,
            catalog.as_ref(),
            published.as_slice(),
            &audit,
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
    role.builtin = false;
    // A console payload cannot mint a role the product clamp or the product
    // delete cascade treats as derived (Task 7 assigns `product_id` from the
    // session product).
    clamp_user_authored_role(&mut role, None)?;
    role.created_at = forge_auth::unix_now();
    role.updated_at = role.created_at;
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    crate::platform_only_menus::validate_tenant_menu_grants(&role.menu_ids)
        .map_err(WebError::BadRequest)?;
    assert_role_name_free(&*catalog, &tenant_id, &role.name, None).await?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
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
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut role): Json<RoleRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.update")?;
    if crate::tenant::is_platform_domain_actor(&user) {
        let before = catalog
            .get_platform_role(id.clone())
            .await
            .map_err(WebError::Internal)?
            .ok_or(WebError::NotFound)?;
        if before.builtin {
            return Err(WebError::Forbidden("builtin_role_immutable".into()));
        }
        let resync = before.status != role.status
            || before.menu_ids != role.menu_ids
            || before.data_scope != role.data_scope;
        let role = save_platform_role(
            &user,
            catalog.as_ref(),
            published.as_slice(),
            &audit,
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
    if before.builtin {
        return Err(WebError::Forbidden("builtin_role_immutable".into()));
    }
    role.id = id;
    role.scope = crate::catalog::RoleScope::Tenant;
    role.tenant_id = Some(tenant_id.clone());
    // Provenance survives the edit; a role is never re-bound to a template.
    role.source_template_id = before.source_template_id.clone();
    role.builtin = false;
    // `system` / `product_id` come from the stored row, never from the payload.
    clamp_user_authored_role(&mut role, Some(&before))?;
    role.created_at = before.created_at;
    role.updated_at = forge_auth::unix_now();
    validate_role_shape(&role).map_err(WebError::BadRequest)?;
    crate::platform_only_menus::validate_tenant_menu_grants(&role.menu_ids)
        .map_err(WebError::BadRequest)?;
    assert_role_name_free(&*catalog, &tenant_id, &role.name, Some(&before.id)).await?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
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
        if before.builtin {
            return Err(WebError::Forbidden("builtin_role_immutable".into()));
        }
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
    if before.builtin {
        return Err(WebError::Forbidden("builtin_role_immutable".into()));
    }
    // Same rule as the deployment branch: a derived system role is rewritten by
    // the product sync, so it is not deletable through the console.
    if before.system {
        return Err(WebError::Forbidden("system_role_immutable".into()));
    }
    // Strip the role from memberships and re-materialize their authorization
    // before deleting the row, so no session keeps permissions of a deleted role.
    crate::authz_sync::resync_role_holders_after_removal(
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        &tenant_id,
        &id,
    )
    .await
    .map_err(WebError::Internal)?;
    catalog
        .delete_role(tenant_id.clone(), id.clone())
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
    template.builtin = false;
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
    if before.builtin {
        return Err(WebError::Forbidden("builtin_template_immutable".into()));
    }
    template.id = id;
    template.builtin = false;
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
    if before.builtin {
        return Err(WebError::Forbidden("builtin_template_immutable".into()));
    }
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
