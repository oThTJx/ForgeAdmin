use super::*;

pub(super) async fn list_invocations(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.invocation.read")?;
    let page = forge_admin_runtime::parse_page_request(&params, 50, 200)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let route = params.get("route").cloned();
    let tenant_id = telemetry_tenant_filter(resolve_query_tenant(
        &user,
        tenant_scoped,
        params.get("tenant_id").cloned(),
        false,
    )?);
    let status = params.get("status").cloned();
    let operation = params.get("operation").cloned();
    let from = params.get("from").cloned();
    let to = params.get("to").cloned();
    #[cfg(feature = "postgres")]
    {
        let (items, total) = plane
            .list_invocations(
                route.as_deref(),
                tenant_id.as_deref(),
                status.as_deref(),
                operation.as_deref(),
                parse_time_bound(from.as_deref(), false),
                parse_time_bound(to.as_deref(), true),
                page.page_size as i64,
                page.offset() as i64,
            )
            .await
            .map_err(map_ai)?;
        Ok(Json(json!({
            "items": items,
            "total": total,
            "page": page.page,
            "pageSize": page.page_size,
        })))
    }
    #[cfg(not(feature = "postgres"))]
    {
        let _ = (plane, route, tenant_id, status, operation, from, to);
        Ok(Json(json!({
            "items": [],
            "total": 0,
            "page": page.page,
            "pageSize": page.page_size,
        })))
    }
}

pub(super) async fn list_usage(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Query(q): Query<UsageQuery>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.usage.read")?;
    let tenant_id = telemetry_tenant_filter(resolve_query_tenant(
        &user,
        tenant_scoped,
        q.tenant_id.clone(),
        false,
    )?);
    #[cfg(feature = "postgres")]
    {
        let (items, source) = plane
            .list_usage(
                q.route.as_deref(),
                tenant_id.as_deref(),
                &q.group_by,
                q.from.as_deref(),
                q.to.as_deref(),
            )
            .await
            .map_err(map_ai)?;
        Ok(Json(json!({ "items": items, "source": source })))
    }
    #[cfg(not(feature = "postgres"))]
    {
        let _ = (plane, q, tenant_id);
        Ok(Json(json!({ "items": [], "source": "invocation" })))
    }
}
