use super::*;

pub(crate) async fn list_roles(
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

pub(crate) async fn validate_role_scope(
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

pub(crate) async fn save_role(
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
