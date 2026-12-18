use super::*;
use crate::catalog::RoleScope;
use crate::tenant::TenantAccess;

fn dict_type_visible(access: Option<&TenantAccess>, row: &DictTypeRecord) -> bool {
    match access {
        Some(TenantAccess::All) => row.data_scope == RoleScope::Deployment,
        Some(TenantAccess::Tenant(tenant)) => {
            row.data_scope == RoleScope::Tenant && row.tenant_id.as_deref() == Some(tenant.as_str())
        }
        None => false,
    }
}

fn dict_item_visible(access: Option<&TenantAccess>, row: &DictItemRecord) -> bool {
    match access {
        Some(TenantAccess::All) => row.data_scope == RoleScope::Deployment,
        Some(TenantAccess::Tenant(tenant)) => {
            row.data_scope == RoleScope::Tenant && row.tenant_id.as_deref() == Some(tenant.as_str())
        }
        None => false,
    }
}

async fn ensure_dict_type_code_unique(
    catalog: &dyn crate::catalog::CatalogStore,
    row: &DictTypeRecord,
) -> Result<(), WebError> {
    let conflict = catalog
        .list_dict_types()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .any(|other| {
            other.id != row.id
                && other.data_scope == row.data_scope
                && other.code == row.code
                && match row.data_scope {
                    RoleScope::Deployment => true,
                    RoleScope::Tenant => other.tenant_id == row.tenant_id,
                }
        });
    if conflict {
        return Err(WebError::BadRequest("dict.type_code_conflict".into()));
    }
    Ok(())
}

async fn ensure_dict_item_value_unique(
    catalog: &dyn crate::catalog::CatalogStore,
    row: &DictItemRecord,
) -> Result<(), WebError> {
    let conflict = catalog
        .list_dict_items(Some(row.type_code.clone()))
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .any(|other| {
            other.id != row.id
                && other.data_scope == row.data_scope
                && other.type_code == row.type_code
                && other.value == row.value
                && match row.data_scope {
                    RoleScope::Deployment => true,
                    RoleScope::Tenant => other.tenant_id == row.tenant_id,
                }
        });
    if conflict {
        return Err(WebError::BadRequest("dict.item_value_conflict".into()));
    }
    Ok(())
}

fn stamp_dict_scope(
    access: Option<&TenantAccess>,
    user: &CurrentUser,
    scope: &crate::tenant::TenantScope,
    requested_tenant: Option<&str>,
) -> Result<(RoleScope, Option<String>), WebError> {
    match access {
        Some(TenantAccess::All) => Ok((RoleScope::Deployment, None)),
        Some(TenantAccess::Tenant(_)) => {
            let tenant = resolve_write_tenant(user, scope, requested_tenant)?
                .ok_or_else(|| WebError::BadRequest("tenant_required".into()))?;
            Ok((RoleScope::Tenant, Some(tenant)))
        }
        None => Err(WebError::Forbidden("tenant_required".into())),
    }
}

pub(crate) async fn list_dict_types(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let access = actor_access(&user, &scope)?;
    let types: Vec<_> = catalog
        .list_dict_types()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .filter(|row| dict_type_visible(access.as_ref(), row))
        .collect();
    let (data, total) = page_records(types, &params)?;
    Ok(Json(json!({
        "data": data,
        "total": total,
        "config_revision": catalog.config_revision(),
    })))
}

pub(crate) async fn save_dict_type(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    let access = actor_access(&user, &scope)?;
    row.code = row.code.trim().to_string();
    row.name = row.name.trim().to_string();
    crate::validate_dict_type(&row).map_err(WebError::BadRequest)?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    let before = catalog
        .list_dict_types()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .find(|t| t.id == row.id);
    if let Some(existing) = &before {
        if !dict_type_visible(access.as_ref(), existing) {
            return Err(WebError::NotFound);
        }
    }
    let requested = row
        .tenant_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| before.as_ref().and_then(|r| r.tenant_id.as_deref()));
    let (data_scope, tenant_id) = stamp_dict_scope(access.as_ref(), &user, &scope, requested)?;
    if let Some(existing) = &before {
        if existing.data_scope != data_scope || existing.tenant_id != tenant_id {
            return Err(WebError::BadRequest("dict.scope_immutable".into()));
        }
    }
    if let Some(tenant) = tenant_id.as_ref() {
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
    row.data_scope = data_scope;
    row.tenant_id = tenant_id;
    ensure_dict_type_code_unique(catalog.as_ref(), &row).await?;
    catalog
        .save_dict_type(row.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.dict_types",
        Some(&row.id),
        "save",
        before.and_then(|o| serde_json::to_value(o).ok()),
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": row })))
}

pub(crate) async fn delete_dict_type(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
    let access = actor_access(&user, &scope)?;
    let before = catalog
        .list_dict_types()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .find(|t| t.id == id);
    let Some(before) = before else {
        return Err(WebError::NotFound);
    };
    if !dict_type_visible(access.as_ref(), &before) {
        return Err(WebError::NotFound);
    }
    catalog
        .delete_dict_type(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.dict_types",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn save_dict_type_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_type(user, State(catalog), State(scope), State(audit), Json(row)).await
}

pub(crate) async fn list_dict_items(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let access = actor_access(&user, &scope)?;
    let items: Vec<_> = catalog
        .list_dict_items(params.get("type_code").map(|s| s.to_string()))
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .filter(|row| dict_item_visible(access.as_ref(), row))
        .collect();
    let (data, total) = page_records(items, &params)?;
    Ok(Json(json!({
        "data": data,
        "total": total,
        "config_revision": catalog.config_revision(),
    })))
}

pub(crate) async fn save_dict_item(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    let access = actor_access(&user, &scope)?;
    row.type_code = row.type_code.trim().to_string();
    row.label = row.label.trim().to_string();
    row.value = row.value.trim().to_string();
    crate::validate_dict_item(&row).map_err(WebError::BadRequest)?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    let before = catalog
        .list_dict_items(None)
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .find(|i| i.id == row.id);
    if let Some(existing) = &before {
        if !dict_item_visible(access.as_ref(), existing) {
            return Err(WebError::NotFound);
        }
    }
    let requested = row
        .tenant_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| before.as_ref().and_then(|r| r.tenant_id.as_deref()));
    let (data_scope, tenant_id) = stamp_dict_scope(access.as_ref(), &user, &scope, requested)?;
    if let Some(existing) = &before {
        if existing.data_scope != data_scope || existing.tenant_id != tenant_id {
            return Err(WebError::BadRequest("dict.scope_immutable".into()));
        }
    }
    // Item must hang under a visible type of the same domain.
    let parent_ok = catalog
        .list_dict_types()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .any(|t| {
            t.code == row.type_code
                && t.data_scope == data_scope
                && t.tenant_id == tenant_id
                && dict_type_visible(access.as_ref(), &t)
        });
    if !parent_ok {
        return Err(WebError::BadRequest("dict.type_not_found".into()));
    }
    row.data_scope = data_scope;
    row.tenant_id = tenant_id;
    ensure_dict_item_value_unique(catalog.as_ref(), &row).await?;
    catalog
        .save_dict_item(row.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.dict_items",
        Some(&row.id),
        "save",
        before.and_then(|o| serde_json::to_value(o).ok()),
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": row })))
}

pub(crate) async fn delete_dict_item(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
    let access = actor_access(&user, &scope)?;
    let before = catalog
        .list_dict_items(None)
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .find(|i| i.id == id);
    let Some(before) = before else {
        return Err(WebError::NotFound);
    };
    if !dict_item_visible(access.as_ref(), &before) {
        return Err(WebError::NotFound);
    }
    catalog
        .delete_dict_item(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.dict_items",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn save_dict_item_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_item(user, State(catalog), State(scope), State(audit), Json(row)).await
}
