use super::*;

pub(super) async fn list_rate_limits(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.rate_limit.read")?;
    Ok(Json(json!({ "items": plane.list_rate_limits() })))
}

pub(super) async fn upsert_rate_limit(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Json(body): Json<RateLimitBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.rate_limit.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    let record = plane
        .upsert_rate_limit(body.id.clone(), body.policy, body.expected_version)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.rate_limit.write",
        &body.id,
        json!({}),
    )
    .await?;
    Ok(Json(json!({ "item": record })))
}

pub(super) async fn delete_rate_limit(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.rate_limit.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    plane.delete_rate_limit(&id).await.map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.rate_limit.delete", &id, json!({})).await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn list_budgets(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.budget.read")?;
    let query = resolve_query_tenant(&user, tenant_scoped, None, true)?;
    let items: Vec<_> = plane
        .list_budgets()
        .into_iter()
        .filter(|budget| record_visible(&query, budget.scope.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "items": items })))
}

pub(super) async fn upsert_budget(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Json(mut body): Json<BudgetBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.budget.write")?;
    body.record.scope.tenant_id =
        resolve_write_tenant(&user, tenant_scoped, body.record.scope.tenant_id)?;
    let id = body.record.id.trim().to_string();
    if tenant_scoped && !crate::tenant_policy::is_platform_admin(&user) {
        if let Some(existing) = plane.get_budget(&id) {
            if existing.scope.tenant_id != body.record.scope.tenant_id {
                // Tenant admins may only rewrite their own tenant policy; a global
                // or foreign-tenant row is platform-owned.
                return Err(WebError::Forbidden("platform_admin_required".into()));
            }
        }
    }
    let before = plane.get_budget(&id);
    let record = plane
        .upsert_budget(body.record, body.expected_version)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.budget.write",
        &id,
        json!({ "before": before.as_ref(), "after": &record }),
    )
    .await?;
    Ok(Json(json!({ "item": record })))
}

pub(super) async fn delete_budget(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.budget.write")?;
    let query = resolve_query_tenant(&user, tenant_scoped, None, true)?;
    let existing = plane.get_budget(&id);
    let Some(existing) = existing else {
        return Err(WebError::NotFound);
    };
    if !record_visible(&query, existing.scope.tenant_id.as_deref()) {
        return Err(WebError::NotFound);
    }
    // Tenant admins cannot delete global budgets.
    if tenant_scoped
        && existing.scope.tenant_id.is_none()
        && !crate::tenant_policy::is_platform_admin(&user)
    {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    plane.delete_budget(&id).await.map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.budget.delete",
        &id,
        json!({ "before": &existing }),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn list_budget_status(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.budget.read")?;
    let query = resolve_query_tenant(&user, tenant_scoped, None, true)?;
    let items: Vec<_> = plane
        .budget_status()
        .map_err(map_ai)?
        .into_iter()
        .filter(|row| record_visible(&query, row.scope.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "items": items })))
}

pub(super) async fn list_budget_alerts(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.budget.read")?;
    let query = resolve_query_tenant(&user, tenant_scoped, None, true)?;
    let items: Vec<_> = plane
        .budget_alerts(200)
        .map_err(map_ai)?
        .into_iter()
        .filter(|row| record_visible(&query, row.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "items": items })))
}
