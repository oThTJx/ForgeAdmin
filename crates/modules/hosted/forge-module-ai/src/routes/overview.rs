use super::*;

pub(super) async fn overview(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
) -> Result<Json<crate::overview::AiOverviewResponse>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    let include_budget = has_permission(&user, "ai.budget.read");
    let include_usage = has_permission(&user, "ai.usage.read");
    let mut data = plane
        .overview(include_budget, include_usage)
        .await
        .map_err(map_ai)?;
    let query = resolve_query_tenant(&user, tenant_scoped, None, true)?;
    data.effective_routes
        .retain(|row| record_visible(&query, row.tenant_id.as_deref()));
    data.effective_ready = data
        .effective_routes
        .iter()
        .filter(|row| row.status == forge_model::EffectiveRouteStatus::Ready)
        .count();
    data.effective_blocked = data.effective_routes.len() - data.effective_ready;
    data.routes = data.effective_routes.len();
    data.budget_policies = plane
        .list_budgets()
        .into_iter()
        .filter(|budget| record_visible(&query, budget.scope.tenant_id.as_deref()))
        .count();
    if let Some(rows) = data.budget_windows.as_mut() {
        rows.retain(|row| record_visible(&query, row.scope.tenant_id.as_deref()));
    }
    Ok(Json(data))
}

pub(super) async fn list_presets(user: CurrentUser) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    let registry = PresetRegistry::builtins();
    let items: Vec<PresetView> = registry
        .ids()
        .filter_map(|id| registry.get(id))
        .map(PresetView::from)
        .collect();
    Ok(Json(json!({ "items": items })))
}
