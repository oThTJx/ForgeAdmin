use super::*;

pub(super) async fn list_routes(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.route.read")?;
    let query = resolve_query_tenant(&user, tenant_scoped, None, true)?;
    let items: Vec<_> = plane
        .list_routes()
        .into_iter()
        .filter(|route| record_visible(&query, route.tenant_id.as_deref()))
        .collect();
    Ok(Json(json!({ "items": items })))
}

pub(super) async fn upsert_route(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    headers: http::HeaderMap,
    Json(mut body): Json<RouteDefinition>,
) -> Result<axum::response::Response, WebError> {
    require_perm(&user, "ai.route.write")?;
    body.tenant_id = resolve_write_tenant(&user, tenant_scoped, body.tenant_id)?;
    let key = body.key.as_str().to_string();
    let expected = parse_if_match_value(
        headers
            .get("if-match")
            .and_then(|value| value.to_str().ok()),
    )?;
    let current = plane
        .list_routes()
        .into_iter()
        .find(|route| route.key.as_str() == key && route.tenant_id == body.tenant_id)
        .map(|route| route.version);
    check_version(current, expected)?;
    body.version = current.map(|version| version + 1).unwrap_or(1);
    plane.upsert_route(body.clone()).await.map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.route.write",
        &key,
        json!({ "fields": ["targets", "requirements"] }),
    )
    .await?;
    let mut response = axum::http::HeaderMap::new();
    response.insert(
        "etag",
        format!("\"{}\"", body.version)
            .parse()
            .map_err(|_| WebError::BadRequest("invalid etag".into()))?,
    );
    Ok((response, Json(json!({ "item": body }))).into_response())
}

pub(super) async fn delete_route(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path(key): Path<String>,
    Query(q): Query<RouteDeleteQuery>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.route.write")?;
    let tenant_id = resolve_write_tenant(&user, tenant_scoped, q.tenant_id)?;
    plane
        .delete_route(&key, tenant_id.as_deref())
        .await
        .map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.route.delete", &key, json!({})).await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn resolve_route(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Json(body): Json<ResolveBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.route.read")?;
    let tenant_id = resolve_context_tenant(&user, tenant_scoped, body.tenant_id)?;
    let route = RouteKey::parse(&body.route).map_err(|e| WebError::BadRequest(e.to_string()))?;
    let snap = plane.live().live();
    let definition = tenant_id
        .as_deref()
        .and_then(|tenant| {
            snap.routes
                .by_tenant
                .get(tenant)
                .and_then(|m| m.get(route.as_str()))
        })
        .or_else(|| snap.routes.global.get(route.as_str()));
    let operation = body
        .operation
        .as_deref()
        .map(|s| serde_json::from_value::<OperationKind>(Value::String(s.into())))
        .transpose()
        .map_err(|e| WebError::BadRequest(e.to_string()))?
        .or_else(|| definition.map(|d| d.operation))
        .unwrap_or(OperationKind::Chat);
    let resolved = RouteResolver::resolve(
        &snap,
        &forge_model::RouteContext {
            route,
            request_operation: operation,
            tenant_id,
            streaming: false,
        },
    )
    .map_err(|e| WebError::BadRequest(e.to_string()))?;
    Ok(Json(json!({
        "control_plane_version": resolved.control_plane_version,
        "route_version": resolved.definition_version,
        "operation": resolved.operation.as_str(),
        "targets": resolved.ordered_targets.iter().map(|t| json!({
            "deployment_id": t.deployment.id,
            "alias": t.deployment.alias,
            "connection_id": t.deployment.connection_id,
            "upstream_model": t.deployment.upstream_model,
            "adapter": t.deployment.endpoint.adapter_id.as_str(),
            "conformance": match t.deployment.conformance {
                forge_model::ConformanceState::Unknown => "unknown",
                forge_model::ConformanceState::ContractFirst => "contract_first",
                forge_model::ConformanceState::Passed => "passed",
                forge_model::ConformanceState::Failed => "failed",
            },
        })).collect::<Vec<_>>(),
    })))
}
