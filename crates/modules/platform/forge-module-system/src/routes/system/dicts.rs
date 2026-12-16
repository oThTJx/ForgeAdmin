use super::*;

pub(crate) async fn list_dict_types(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let types = catalog
        .list_dict_types()
        .await
        .map_err(WebError::Internal)?;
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
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    row.code = row.code.trim().to_string();
    row.name = row.name.trim().to_string();
    crate::validate_dict_type(&row).map_err(WebError::BadRequest)?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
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
        None,
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": row })))
}

pub(crate) async fn delete_dict_type(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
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
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn save_dict_type_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictTypeRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_type(user, State(catalog), State(audit), Json(row)).await
}

pub(crate) async fn list_dict_items(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.access")?;
    let items = catalog
        .list_dict_items(params.get("type_code").map(|s| s.to_string()))
        .await
        .map_err(WebError::Internal)?;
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
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.update")?;
    row.type_code = row.type_code.trim().to_string();
    row.label = row.label.trim().to_string();
    row.value = row.value.trim().to_string();
    crate::validate_dict_item(&row).map_err(WebError::BadRequest)?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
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
        None,
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": row })))
}

pub(crate) async fn delete_dict_item(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.dict.delete")?;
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
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn save_dict_item_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<DictItemRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_dict_item(user, State(catalog), State(audit), Json(row)).await
}
