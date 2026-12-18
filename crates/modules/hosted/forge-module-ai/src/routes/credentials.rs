use super::*;

pub(super) async fn list_credentials(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    Path(connection_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    // The connection id is not an authorization token: resolve the session's
    // scope and require that scope to own the connection before listing its
    // credentials (design §2: a shell never reads another scope's config).
    let requested = match &user.tenant {
        forge_auth::TenantBinding::Global => "deployment",
        forge_auth::TenantBinding::Tenant { .. } if user.product_id.is_some() => "tenant_product",
        forge_auth::TenantBinding::Tenant { .. } => "tenant",
    };
    let scope =
        super::connections::resolve_connection_scope(&user, Some(requested), None, None)?;
    if plane.get_connection(&scope, &connection_id).is_none() {
        return Err(WebError::Forbidden("data_scope_forbidden".into()));
    }
    let items: Vec<Value> = plane
        .list_credentials(&scope, &connection_id)
        .await
        .map_err(map_ai)?
        .into_iter()
        .map(|c| {
            json!({
                "id": c.id,
                "connection_id": c.connection_id,
                "label": c.label,
                "priority": c.priority,
                "weight": c.weight,
                "enabled": c.enabled,
                "secret_present": c.secret_present,
                "health": c.health,
                "cooling_until_unix_ms": c.cooling_until_unix_ms,
                "last_rate_limit_reason": c.last_rate_limit_reason,
                // Never serialize secret material or raw vault path values beyond presence.
            })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

pub(super) async fn upsert_credential(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path(connection_id): Path<String>,
    Json(body): Json<CredentialBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    let scope = credential_scope(&user, &plane, &connection_id)?;
    let secret_set = body.secret.is_some();
    let cred = ProviderCredential {
        id: body.id.clone(),
        connection_id: connection_id.clone(),
        label: body.label,
        secret_ref: credential_vault_ref(&body.id),
        priority: body.priority,
        weight: body.weight,
        enabled: body.enabled,
        limits: Default::default(),
    };
    let view = plane
        .upsert_credential(&scope, cred, body.secret)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.credential.write",
        &body.id,
        json!({
            "fields": if secret_set { vec!["label", "secret"] } else { vec!["label"] }
        }),
    )
    .await?;
    Ok(Json(json!({
        "item": {
            "id": view.id,
            "connection_id": view.connection_id,
            "label": view.label,
            "priority": view.priority,
            "weight": view.weight,
            "enabled": view.enabled,
            "secret_present": view.secret_present,
            "health": view.health,
            "cooling_until_unix_ms": view.cooling_until_unix_ms,
            "last_rate_limit_reason": view.last_rate_limit_reason,
        }
    })))
}

pub(super) async fn delete_credential(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path((connection_id, credential_id)): Path<(String, String)>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    let scope = credential_scope(&user, &plane, &connection_id)?;
    plane
        .delete_credential(&scope, &connection_id, &credential_id)
        .await
        .map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.credential.delete",
        &credential_id,
        json!({ "fields": ["secret"] }),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// The session scope must own the connection whose credentials are touched;
/// the connection id alone is not an authorization token.
fn credential_scope(
    user: &CurrentUser,
    plane: &SharedAdminPlane,
    connection_id: &str,
) -> Result<crate::ConnectionScope, WebError> {
    let requested = match &user.tenant {
        forge_auth::TenantBinding::Global => "deployment",
        forge_auth::TenantBinding::Tenant { .. } if user.product_id.is_some() => "tenant_product",
        forge_auth::TenantBinding::Tenant { .. } => "tenant",
    };
    let scope =
        super::connections::resolve_connection_scope(user, Some(requested), None, None)?;
    if plane.get_connection(&scope, connection_id).is_none() {
        return Err(WebError::Forbidden("data_scope_forbidden".into()));
    }
    Ok(scope)
}
