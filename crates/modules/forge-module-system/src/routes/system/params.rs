use super::*;

pub(crate) async fn list_params(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.access")?;
    let params_rows = catalog.list_params().await.map_err(WebError::Internal)?;
    let (data, total) = page_records(params_rows, &params)?;
    Ok(Json(json!({
        "data": data,
        "total": total,
        "config_revision": catalog.config_revision(),
    })))
}

pub(crate) async fn save_param(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<ParamRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.update")?;
    row.key = row.key.trim().to_string();
    crate::validate_param(&row).map_err(WebError::BadRequest)?;
    if row.id.is_empty() {
        row.id = Uuid::new_v4().to_string();
    }
    catalog
        .save_param(row.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.params",
        Some(&row.id),
        "save",
        None,
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": row })))
}

pub(crate) async fn delete_param(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.param.delete")?;
    catalog
        .delete_param(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.params",
        Some(&id),
        "delete",
        None,
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn save_param_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut row): Json<ParamRecord>,
) -> Result<Json<Value>, WebError> {
    row.id = id;
    save_param(user, State(catalog), State(audit), Json(row)).await
}
