use super::*;

pub(crate) async fn list_permission_codes(
    user: CurrentUser,
    State(codes): State<SharedPermissionCodes>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    Ok(Json(json!({ "data": codes.as_slice() })))
}

pub(crate) async fn list_menus_admin(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_any_perm(&user, &["system.menu.access", "system.role.access"])?;
    let mut menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    menus.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    let total = menus.len();
    Ok(Json(json!({ "data": menus, "total": total })))
}

pub(crate) async fn menus_tree(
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

pub(crate) async fn permission_tree(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let mut menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    menus.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    Ok(Json(json!({ "data": build_menu_tree(&menus) })))
}

pub(crate) async fn save_menu(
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

pub(crate) async fn save_menu_put(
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

pub(crate) async fn delete_menu(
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

pub(crate) async fn reorder_menus(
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
