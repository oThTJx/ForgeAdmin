use super::*;

pub(super) async fn list_models(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.model.read")?;
    let items: Vec<Value> = plane
        .list_deployments()
        .into_iter()
        .map(|dep| {
            let version = plane.deployment_version(&dep.id).unwrap_or(1);
            let mut value = json!(dep);
            if let Some(obj) = value.as_object_mut() {
                obj.insert("version".into(), json!(version));
            }
            value
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

pub(super) async fn upsert_model(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    headers: http::HeaderMap,
    Json(body): Json<ModelDeployment>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.model.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    let expected = parse_if_match_value(
        headers
            .get("if-match")
            .and_then(|value| value.to_str().ok()),
    )?;
    let id = body.id.clone();
    let version = plane
        .upsert_deployment_versioned(body.clone(), expected)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.model.write",
        &id,
        json!({ "fields": ["upstream_model", "endpoint", "billing"] }),
    )
    .await?;
    Ok(Json(json!({ "item": body, "version": version })))
}

pub(super) async fn delete_model(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    headers: http::HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.model.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    let expected = parse_if_match_value(
        headers
            .get("if-match")
            .and_then(|value| value.to_str().ok()),
    )?;
    plane
        .delete_deployment_versioned(&id, expected)
        .await
        .map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.model.delete", &id, json!({})).await?;
    Ok(Json(json!({ "ok": true })))
}
