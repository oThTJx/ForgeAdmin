use super::*;

pub(super) async fn list_connections(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    let items: Vec<Value> = plane
        .list_connections()
        .into_iter()
        .map(|conn| {
            let version = plane.connection_version(&conn.id).unwrap_or(1);
            let mut value = json!(conn);
            if let Some(obj) = value.as_object_mut() {
                obj.insert("version".into(), json!(version));
            }
            value
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

pub(super) async fn upsert_connection(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    headers: http::HeaderMap,
    Json(body): Json<ConnectionBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    require_platform_admin(&user, tenant_scoped)?;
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
        .upsert_connection_versioned(conn.clone(), expected)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.connection.write",
        &body.id,
        json!({ "fields": ["display_name", "base_url", "enabled"] }),
    )
    .await?;
    Ok(Json(json!({ "item": conn, "version": version })))
}

pub(super) async fn delete_connection(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    headers: http::HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    let expected = parse_if_match_value(
        headers
            .get("if-match")
            .and_then(|value| value.to_str().ok()),
    )?;
    plane
        .delete_connection_versioned(&id, expected)
        .await
        .map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.connection.delete", &id, json!({})).await?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn test_connection(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.test")?;
    require_platform_admin(&user, tenant_scoped)?;
    let conn = plane
        .list_connections()
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| WebError::BadRequest("unknown connection".into()))?;
    let creds = plane.list_credentials(&id).await.map_err(map_ai)?;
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
        match plane.discover_models(&id).await {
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
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.model.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    let discovered = plane.discover_models(&id).await.map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.connection.discover_models",
        &id,
        json!({
            "count": discovered.models.len(),
            "credential_id": discovered.credential_id,
            "auth": discovered.auth,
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
