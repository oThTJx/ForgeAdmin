use super::*;
use crate::ConnectionScope;
use std::collections::BTreeMap;

/// Resolve the explicit connection scope for an AI connection request.
///
/// - `deployment` requires the control shell (`TenantBinding::Global`) and takes
///   no tenant/product id.
/// - `tenant` requires a tenant-base shell (`TenantBinding::Tenant`, no product)
///   and pins the scope to the session tenant; a conflicting `tenant_id` is
///   rejected.
/// - `tenant_product` requires a product shell (`product_id` set) with a trusted
///   pinned `tenant_product_id()`; any requested tenant/product must match it.
///
/// Missing/unknown scopes are 400s; cross-scope requests are 403. There is no
/// fallback to deployment/tenant and no fallback to the bootstrap/default seed.
pub(super) fn resolve_connection_scope(
    user: &CurrentUser,
    requested_scope: Option<&str>,
    requested_tenant: Option<&str>,
    requested_tenant_product: Option<&str>,
) -> Result<ConnectionScope, WebError> {
    let raw = requested_scope
        .ok_or_else(|| WebError::BadRequest("data_scope_required".into()))?;
    let requested_tenant = requested_tenant.map(str::trim).filter(|t| !t.is_empty());
    let requested_product = requested_tenant_product
        .map(str::trim)
        .filter(|p| !p.is_empty());
    match raw {
        "deployment" => {
            if !matches!(user.tenant, forge_auth::TenantBinding::Global) {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            if requested_tenant.is_some() {
                return Err(WebError::BadRequest("deployment_takes_no_tenant".into()));
            }
            if requested_product.is_some() {
                return Err(WebError::BadRequest(
                    "deployment_takes_no_tenant_product".into(),
                ));
            }
            Ok(ConnectionScope::Deployment)
        }
        "tenant" => {
            let forge_auth::TenantBinding::Tenant { tenant_id } = &user.tenant else {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            };
            if user.product_id.is_some() {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            let tenant = forge_kernel::core::validate_tenant_id(tenant_id)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            if let Some(requested) = requested_tenant {
                if requested != tenant {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            if requested_product.is_some() {
                return Err(WebError::BadRequest(
                    "tenant_takes_no_tenant_product".into(),
                ));
            }
            ConnectionScope::tenant(tenant)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
        }
        "tenant_product" => {
            let forge_auth::TenantBinding::Tenant { tenant_id } = &user.tenant else {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            };
            if user.product_id.is_none() {
                return Err(WebError::Forbidden(
                    "tenant_product_requires_product_shell".into(),
                ));
            }
            let tenant = forge_kernel::core::validate_tenant_id(tenant_id)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            let pinned = user
                .tenant_product_id()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))?;
            if let Some(requested) = requested_tenant {
                if requested != tenant {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            if let Some(requested) = requested_product {
                if requested != pinned {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            ConnectionScope::tenant_product(tenant, pinned)
                .map_err(|_| WebError::Forbidden("tenant_product_invalid".into()))
        }
        _ => Err(WebError::BadRequest("invalid_data_scope".into())),
    }
}

fn scope_from_query(params: &BTreeMap<String, String>) -> (Option<&str>, Option<&str>, Option<&str>) {
    (
        params.get("data_scope").map(String::as_str),
        params.get("tenant_id").map(String::as_str),
        params.get("tenant_product_id").map(String::as_str),
    )
}

fn scope_fields(scope: &ConnectionScope) -> Value {
    json!({
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
    })
}

pub(super) async fn list_connections(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    let (scope_raw, tenant_raw, tenant_product_raw) = scope_from_query(&params);
    let scope = resolve_connection_scope(&user, scope_raw, tenant_raw, tenant_product_raw)?;
    let items: Vec<Value> = plane
        .list_connections(&scope)
        .into_iter()
        .map(|conn| {
            let version = plane.connection_version(&scope, &conn.id).unwrap_or(1);
            let mut value = json!(conn);
            if let Some(obj) = value.as_object_mut() {
                obj.insert("version".into(), json!(version));
                obj.insert("data_scope".into(), json!(scope.as_str()));
                obj.insert(
                    "tenant_id".into(),
                    match scope.tenant_id() {
                        Some(tenant) => json!(tenant),
                        None => Value::Null,
                    },
                );
                obj.insert(
                    "tenant_product_id".into(),
                    match scope.tenant_product_id() {
                        Some(tenant_product) => json!(tenant_product),
                        None => Value::Null,
                    },
                );
            }
            value
        })
        .collect();
    Ok(Json(json!({
        "items": items,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
    })))
}

pub(super) async fn upsert_connection(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    headers: http::HeaderMap,
    Json(body): Json<ConnectionBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    let scope = resolve_connection_scope(
        &user,
        body.data_scope.as_deref(),
        body.tenant_id.as_deref(),
        body.tenant_product_id.as_deref(),
    )?;
    let expected = parse_if_match_value(
        headers
            .get("if-match")
            .and_then(|value| value.to_str().ok()),
    )?;
    let conn = ProviderConnection {
        id: body.id.clone(),
        preset_id: body.preset_id,
        display_name: body.display_name,
        base_url: body.base_url,
        enabled: body.enabled,
    };
    let version = plane
        .upsert_connection_versioned(&scope, conn.clone(), expected)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.connection.write",
        &body.id,
        json!({
            "fields": ["display_name", "base_url", "enabled"],
            "data_scope": scope.as_str(),
            "tenant_id": scope.tenant_id(),
            "tenant_product_id": scope.tenant_product_id(),
        }),
    )
    .await?;
    let mut response = scope_fields(&scope);
    if let Some(obj) = response.as_object_mut() {
        obj.insert("item".into(), json!(conn));
        obj.insert("version".into(), json!(version));
    }
    Ok(Json(response))
}

pub(super) async fn delete_connection(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Query(params): Query<BTreeMap<String, String>>,
    headers: http::HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    let (scope_raw, tenant_raw, tenant_product_raw) = scope_from_query(&params);
    let scope = resolve_connection_scope(&user, scope_raw, tenant_raw, tenant_product_raw)?;
    let expected = parse_if_match_value(
        headers
            .get("if-match")
            .and_then(|value| value.to_str().ok()),
    )?;
    plane
        .delete_connection_versioned(&scope, &id, expected)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.connection.delete",
        &id,
        json!({
            "data_scope": scope.as_str(),
            "tenant_id": scope.tenant_id(),
            "tenant_product_id": scope.tenant_product_id(),
        }),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn test_connection(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Query(params): Query<BTreeMap<String, String>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.test")?;
    let (scope_raw, tenant_raw, tenant_product_raw) = scope_from_query(&params);
    let scope = resolve_connection_scope(&user, scope_raw, tenant_raw, tenant_product_raw)?;
    let conn = plane
        .get_connection(&scope, &id)
        .ok_or_else(|| WebError::BadRequest("unknown connection".into()))?;
    let creds = plane
        .list_credentials(&scope, &id)
        .await
        .map_err(map_ai)?;
    let with_secret = creds.iter().filter(|c| c.secret_present).count();

    // Spec §5.7: never claim authentication success from secret presence alone.
    // model_list uses the bounded live probe when a secret exists; generation stays skipped.
    let egress = match validate_base_url(&conn.base_url, false) {
        Ok(_) => json!({
            "ok": true,
            "skipped": false,
            "base_url": conn.base_url,
        }),
        Err(err) => json!({
            "ok": false,
            "skipped": false,
            "base_url": conn.base_url,
            "code": err.code(),
            "reason": err.message(),
        }),
    };

    let model_list = if with_secret == 0 {
        json!({
            "ok": Value::Null,
            "skipped": true,
            "reason": "no credential secret present for live model discovery",
            "credential_count": creds.len(),
            "secrets_present": with_secret,
        })
    } else if egress.get("ok") != Some(&Value::Bool(true)) {
        json!({
            "ok": false,
            "skipped": false,
            "reason": "egress validation failed; live model discovery not attempted",
            "credential_count": creds.len(),
            "secrets_present": with_secret,
        })
    } else {
        match plane.discover_models(&scope, &id).await {
            Ok(discovered) => json!({
                "ok": true,
                "skipped": false,
                "count": discovered.models.len(),
                "credential_id": discovered.credential_id,
                "auth": discovered.auth,
            }),
            Err(err) => json!({
                "ok": false,
                "skipped": false,
                "code": err.code(),
                "reason": err.message(),
                "credential_count": creds.len(),
                "secrets_present": with_secret,
            }),
        }
    };

    audit(
        &audit_sink,
        &user,
        "ai.connection.test",
        &id,
        json!({
            "egress_ok": egress.get("ok").and_then(|v| v.as_bool()),
            "model_list_ok": model_list.get("ok").and_then(|v| v.as_bool()),
            "secrets_present": with_secret,
            "credential_count": creds.len(),
            "data_scope": scope.as_str(),
            "tenant_id": scope.tenant_id(),
            "tenant_product_id": scope.tenant_product_id(),
        }),
    )
    .await?;

    Ok(Json(json!({
        "authentication": {
            "ok": Value::Null,
            "skipped": true,
            "reason": "live authentication probe not enabled; secret presence is not treated as success",
            "credential_count": creds.len(),
            "secrets_present": with_secret,
        },
        "egress": egress,
        "model_list": model_list,
        "generation": {
            "ok": Value::Null,
            "skipped": true,
            "reason": "live generation probe not enabled",
        },
    })))
}

pub(super) async fn discover_connection_models(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Query(params): Query<BTreeMap<String, String>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.model.write")?;
    let (scope_raw, tenant_raw, tenant_product_raw) = scope_from_query(&params);
    let scope = resolve_connection_scope(&user, scope_raw, tenant_raw, tenant_product_raw)?;
    let discovered = plane
        .discover_models(&scope, &id)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.connection.discover_models",
        &id,
        json!({
            "count": discovered.models.len(),
            "credential_id": discovered.credential_id,
            "auth": discovered.auth,
            "data_scope": scope.as_str(),
            "tenant_id": scope.tenant_id(),
            "tenant_product_id": scope.tenant_product_id(),
        }),
    )
    .await?;
    Ok(Json(json!({
        "connection_id": discovered.connection_id,
        "credential_id": discovered.credential_id,
        "auth": discovered.auth,
        "items": discovered.models,
    })))
}
