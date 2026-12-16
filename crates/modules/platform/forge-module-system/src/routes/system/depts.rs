use super::*;

pub(crate) async fn list_depts(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.access")?;
    let access = actor_access(&user, &scope)?;
    let tenant_filter = access_filter(access.as_ref());
    // Filter **before** paging so `total` describes the visible tenants.
    let depts: Vec<DeptRecord> = catalog
        .list_depts()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .filter(|d| tenant_filter.is_none() || d.tenant_id.as_deref() == tenant_filter)
        .collect();
    let (data, total) = page_records(depts, &params)?;
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(crate) async fn save_dept(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.update")?;
    let access = actor_access(&user, &scope)?;
    if dept.id.is_empty() {
        dept.id = Uuid::new_v4().to_string();
    }
    let before = catalog
        .get_dept(dept.id.clone())
        .await
        .map_err(WebError::Internal)?;
    // A department of another tenant is not addressable: report it as missing so
    // the caller cannot overwrite (or probe) it.
    if let Some(existing) = &before {
        if !access_visible(access.as_ref(), existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
    }
    let requested_tenant = dept
        .tenant_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| before.as_ref().and_then(|row| row.tenant_id.clone()));
    // A department is tenant-owned in **both** modes: single mode stamps the
    // reserved `default`, multi mode resolves the session tenant (or the tenant a
    // platform operator selected). There is no tenant-less department.
    let target_tenant = resolve_write_tenant(&user, &scope, requested_tenant.as_deref())?
        .ok_or_else(|| WebError::BadRequest("tenant_required".into()))?;
    if let Some(existing) = before.as_ref().and_then(|row| row.tenant_id.as_deref()) {
        if existing != target_tenant {
            return Err(WebError::BadRequest("dept.tenant_immutable".into()));
        }
    }
    match catalog
        .get_tenant(target_tenant.clone())
        .await
        .map_err(WebError::Internal)?
    {
        Some(record) if record.status == crate::catalog::TenantStatus::Disabled => {
            return Err(WebError::Forbidden("tenant_disabled".into()));
        }
        Some(_) => {}
        None => catalog
            .ensure_tenant(target_tenant.clone())
            .await
            .map_err(WebError::Internal)?,
    }
    dept.tenant_id = Some(target_tenant);
    // Only a *changed* parent link is validated — the same rule as a user's
    // `dept_id`: a form re-sends the stored value on every edit, so a stored
    // parent (a row predating required mode) would otherwise freeze
    // the department against renames and re-sorts.
    let next_parent = dept.parent_id.take().filter(|p| !p.trim().is_empty());
    let parent_unchanged = before.as_ref().is_some_and(|existing| {
        existing
            .parent_id
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            == next_parent.as_deref()
    });
    if !parent_unchanged {
        validate_dept_parent(
            &scope,
            dept.tenant_id.as_deref(),
            &*catalog,
            next_parent.as_deref(),
        )
        .await?;
    }
    dept.parent_id = next_parent;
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

pub(crate) async fn save_dept_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut dept): Json<DeptRecord>,
) -> Result<Json<Value>, WebError> {
    dept.id = id;
    save_dept(
        user,
        State(catalog),
        State(users),
        State(scope),
        State(audit),
        Json(dept),
    )
    .await
}

pub(crate) async fn delete_dept(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dept.delete")?;
    let access = actor_access(&user, &scope)?;
    let before = catalog
        .get_dept(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let Some(before) = before else {
        return Err(WebError::NotFound);
    };
    if !access_visible(access.as_ref(), before.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    // Capture the roles whose custom scope names this department: the delete
    // strips the id, and their holders must be re-materialized so no session
    // keeps a scope pointing at a row that no longer exists.
    let affected = catalog
        .remove_dept_from_roles(id.clone())
        .await
        .map_err(WebError::Internal)?;
    catalog
        .delete_dept(id.clone())
        .await
        .map_err(WebError::Internal)?;
    // `dept_ids` may only name departments of the role's own tenant, so the
    // affected roles all belong to the department's tenant.
    if let Some(tenant) = before.tenant_id.as_deref() {
        for role_id in &affected {
            resync_role_holders(&*catalog, &*users, &*inv, tenant, role_id)
                .await
                .map_err(WebError::Internal)?;
        }
    }
    refresh_dept_scopes(&*catalog, &*users).await?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.depts",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn validate_dept_parent(
    scope: &crate::tenant::TenantScope,
    tenant: Option<&str>,
    catalog: &dyn crate::catalog::CatalogStore,
    parent_id: Option<&str>,
) -> Result<(), WebError> {
    let Some(parent_id) = parent_id.filter(|p| !p.trim().is_empty()) else {
        return Ok(());
    };
    let parent = catalog
        .get_dept(parent_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    match parent {
        Some(parent) if !scope.is_multi() || parent.tenant_id.as_deref() == tenant => Ok(()),
        _ => Err(WebError::BadRequest(DEPT_PARENT_INVALID.into())),
    }
}

pub(crate) async fn refresh_dept_scopes(
    catalog: &dyn crate::catalog::CatalogStore,
    users: &dyn forge_auth::UserDirectory,
) -> Result<(), WebError> {
    use crate::dept_scope::{encode, subtree_ids, DEPT_SCOPE_ATTR};
    let depts = catalog.list_depts().await.map_err(WebError::Internal)?;
    let memberships = catalog
        .list_all_memberships()
        .await
        .map_err(WebError::Internal)?;
    for membership in memberships {
        let user_id = membership.user_id;
        let scope = membership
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
