use super::*;

pub(super) async fn list_prompts(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.prompt.read")?;
    Ok(Json(json!({ "items": plane.list_prompts() })))
}

pub(super) async fn upsert_prompt(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Json(body): Json<PromptAdminRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.prompt.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    let key = body.key.clone();
    plane.upsert_prompt(body.clone()).await.map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.prompt.write", &key, json!({})).await?;
    Ok(Json(json!({ "item": body })))
}

pub(super) async fn publish_prompt(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path((key, version)): Path<(String, String)>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.prompt.publish")?;
    require_platform_admin(&user, tenant_scoped)?;
    plane
        .publish_prompt_version(&key, &version)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.prompt.publish",
        &key,
        json!({ "version": version }),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn delete_prompt(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path(key): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.prompt.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    plane.delete_prompt(&key).await.map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.prompt.delete", &key, json!({})).await?;
    Ok(Json(json!({ "ok": true })))
}
