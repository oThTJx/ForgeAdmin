//! Admin HTTP routes contributed by `forge.module.ai`.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{has_permission, require_permission as require_perm, CurrentUser};
use forge_model::{
    validate_base_url, CredentialPool, ModelDeployment, PresetRegistry, ProviderConnection,
    ProviderCredential, RateLimitPolicy, RouteDefinition, RouteResolver, SnapshotStore,
};
use forge_module_ai_api::{AiError, AiGateway, OperationKind, RouteKey};
use forge_secret::{credential_vault_ref, SecretStore};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::admin_plane::{AdminPlane, AdminPlaneOptions, PromptAdminRecord};
use crate::seed::AiBootstrapSeed;
#[cfg(feature = "postgres")]
use crate::store::ControlPlaneStore;
use crate::tenant_policy::{
    record_visible, require_platform_admin, resolve_context_tenant, resolve_query_tenant,
    resolve_write_tenant, QueryTenant,
};

pub type SharedAiGateway = Arc<dyn AiGateway>;
pub type SharedAdminPlane = Arc<AdminPlane>;

#[derive(Clone)]
pub struct AiHttpState {
    pub gateway: SharedAiGateway,
    pub plane: SharedAdminPlane,
    pub audit: SharedAudit,
    /// Host `FORGE_TENANT_MODE=required` closed at assemble time.
    pub tenant_scoped: bool,
}

#[derive(Clone)]
pub struct AiModuleBuildInput {
    pub secret_store: Arc<dyn SecretStore>,
    pub gateway: SharedAiGateway,
    pub audit: SharedAudit,
    pub snapshot: SnapshotStore,
    pub bootstrap: Option<AiBootstrapSeed>,
    /// Host-owned plane (already wired to store/pool). When set, replaces fresh construction.
    pub plane: Option<SharedAdminPlane>,
    #[cfg(feature = "postgres")]
    pub store: Option<ControlPlaneStore>,
    pub credential_pool: Option<Arc<CredentialPool>>,
    /// Mirror of host `FORGE_TENANT_MODE=required`.
    pub tenant_scoped: bool,
}

macro_rules! ai_from_ref {
    ($field:ident, $ty:ty) => {
        impl axum::extract::FromRef<AiHttpState> for $ty {
            fn from_ref(state: &AiHttpState) -> Self {
                state.$field.clone()
            }
        }
    };
}
ai_from_ref!(gateway, SharedAiGateway);
ai_from_ref!(plane, SharedAdminPlane);
ai_from_ref!(audit, SharedAudit);

/// Extractable host tenancy flag (`FORGE_TENANT_MODE=required`).
#[derive(Clone, Copy, Debug)]
pub struct AiTenantScoped(pub bool);

impl axum::extract::FromRef<AiHttpState> for AiTenantScoped {
    fn from_ref(state: &AiHttpState) -> Self {
        Self(state.tenant_scoped)
    }
}

fn map_ai(err: AiError) -> WebError {
    use forge_module_ai_api::error_codes as codes;
    match err.code() {
        codes::AI_VERSION_CONFLICT => WebError::Conflict("version_conflict".into()),
        codes::AI_ROUTE_NOT_FOUND | codes::AI_PROMPT_NOT_FOUND => WebError::NotFound,
        codes::AI_INVALID_REQUEST
        | codes::AI_ROUTE_KIND_MISMATCH
        | codes::AI_PROMPT_VARIABLE_MISSING
        | codes::AI_PROMPT_VALIDATION_FAILED
        | codes::AI_SCHEMA_VALIDATION_FAILED => WebError::BadRequest(err.message().to_string()),
        codes::AI_RATE_LIMITED | codes::AI_QUOTA_EXHAUSTED | codes::AI_BUDGET_EXCEEDED => {
            WebError::TooManyRequests(err.message().to_string())
        }
        codes::AI_PROVIDER_UNAVAILABLE
        | codes::AI_PROVIDER_AUTH
        | codes::AI_ALL_CREDENTIALS_COOLING
        | codes::AI_BUDGET_UNAVAILABLE => WebError::Unavailable(err.message().to_string()),
        _ => WebError::Internal(err.message().to_string()),
    }
}

fn parse_if_match_value(raw: Option<&str>) -> Result<Option<u64>, WebError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let raw = raw.trim();
    if raw == "*" {
        return Ok(None);
    }
    let raw = raw.trim_matches('"');
    raw.parse::<u64>()
        .map(Some)
        .map_err(|_| WebError::BadRequest("invalid If-Match".into()))
}

fn check_version(current: Option<u64>, expected: Option<u64>) -> Result<(), WebError> {
    match expected {
        None => Ok(()),
        Some(expected) if current == Some(expected) => Ok(()),
        Some(_) => Err(WebError::Conflict("version_conflict".into())),
    }
}

async fn audit(
    audit: &SharedAudit,
    user: &CurrentUser,
    action: &str,
    record_id: &str,
    detail: Value,
) -> Result<(), WebError> {
    append_audit(
        &**audit,
        Some(&user.user.id),
        "ai",
        Some(record_id),
        action,
        None,
        Some(detail),
    )
    .await
}

async fn overview(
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

#[derive(Debug, Clone, serde::Serialize)]
struct PresetEndpointView {
    adapter_id: String,
    endpoint_path: String,
    method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_path: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
struct PresetView {
    id: String,
    version: u32,
    display_name: String,
    auth: forge_model::AuthScheme,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    docs_url: Option<String>,
    operation_defaults: std::collections::BTreeMap<String, PresetEndpointView>,
    rate_limit_defaults: std::collections::BTreeMap<String, RateLimitPolicy>,
    capability_defaults: std::collections::BTreeMap<String, forge_model::OperationCapabilities>,
    suggested_operations: Vec<String>,
    suggested_models: Vec<forge_model::SuggestedModel>,
}

impl From<&forge_model::ProviderPreset> for PresetView {
    fn from(preset: &forge_model::ProviderPreset) -> Self {
        let operation_defaults = preset
            .operation_defaults
            .iter()
            .map(|(operation, endpoint)| {
                (
                    operation.as_str().to_string(),
                    PresetEndpointView {
                        adapter_id: endpoint.adapter_id.as_str().to_string(),
                        endpoint_path: endpoint.endpoint_path.clone(),
                        method: match endpoint.method {
                            forge_model::HttpMethod::Get => "get",
                            forge_model::HttpMethod::Post => "post",
                            forge_model::HttpMethod::Put => "put",
                            forge_model::HttpMethod::Delete => "delete",
                        }
                        .to_string(),
                        stream_path: endpoint.stream_path.clone(),
                    },
                )
            })
            .collect();
        let rate_limit_defaults = preset
            .rate_limit_defaults
            .iter()
            .map(|(operation, policy)| (operation.as_str().to_string(), policy.clone()))
            .collect();
        let capability_defaults = preset
            .capability_defaults
            .iter()
            .map(|(operation, caps)| (operation.as_str().to_string(), caps.clone()))
            .collect();
        Self {
            id: preset.id.clone(),
            version: preset.version,
            display_name: preset.display_name.clone(),
            auth: preset.auth,
            default_base_url: preset.default_base_url.clone(),
            docs_url: preset.docs_url.clone(),
            operation_defaults,
            rate_limit_defaults,
            capability_defaults,
            suggested_operations: preset
                .operation_defaults
                .keys()
                .map(|operation| operation.as_str().to_string())
                .collect(),
            suggested_models: preset.suggested_models.clone(),
        }
    }
}

async fn list_presets(user: CurrentUser) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    let registry = PresetRegistry::builtins();
    let items: Vec<PresetView> = registry
        .ids()
        .filter_map(|id| registry.get(id))
        .map(PresetView::from)
        .collect();
    Ok(Json(json!({ "items": items })))
}

async fn list_connections(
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

#[derive(Debug, Deserialize)]
struct ConnectionBody {
    id: String,
    #[serde(default)]
    preset_id: Option<String>,
    display_name: String,
    base_url: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_true() -> bool {
    true
}

async fn upsert_connection(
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

async fn delete_connection(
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

async fn list_credentials(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    Path(connection_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    let items: Vec<Value> = plane
        .list_credentials(&connection_id)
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

#[derive(Debug, Deserialize)]
struct CredentialBody {
    id: String,
    label: String,
    #[serde(default)]
    priority: i32,
    #[serde(default = "default_weight")]
    weight: u32,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    secret: Option<String>,
}

fn default_weight() -> u32 {
    1
}

async fn upsert_credential(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path(connection_id): Path<String>,
    Json(body): Json<CredentialBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    require_platform_admin(&user, tenant_scoped)?;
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
        .upsert_credential(cred, body.secret)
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

async fn delete_credential(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    State(AiTenantScoped(tenant_scoped)): State<AiTenantScoped>,
    Path((connection_id, credential_id)): Path<(String, String)>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    require_platform_admin(&user, tenant_scoped)?;
    plane
        .delete_credential(&connection_id, &credential_id)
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

async fn test_connection(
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

async fn discover_connection_models(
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

async fn list_models(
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

async fn upsert_model(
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

async fn delete_model(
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

async fn list_routes(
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

async fn upsert_route(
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

#[derive(Debug, Deserialize)]
struct RouteDeleteQuery {
    #[serde(default)]
    tenant_id: Option<String>,
}

async fn delete_route(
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

#[derive(Debug, Deserialize)]
struct ResolveBody {
    route: String,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    operation: Option<String>,
}

async fn resolve_route(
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

async fn list_rate_limits(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.rate_limit.read")?;
    Ok(Json(json!({ "items": plane.list_rate_limits() })))
}

#[derive(Debug, Deserialize)]
struct RateLimitBody {
    id: String,
    policy: RateLimitPolicy,
    #[serde(default)]
    expected_version: Option<u64>,
}

async fn upsert_rate_limit(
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

async fn delete_rate_limit(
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

async fn list_budgets(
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

#[derive(Debug, Deserialize)]
struct BudgetBody {
    #[serde(flatten)]
    record: forge_model::BudgetPolicyRecord,
    #[serde(default)]
    expected_version: Option<u64>,
}

async fn upsert_budget(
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

async fn delete_budget(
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

async fn list_budget_status(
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

async fn list_budget_alerts(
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

async fn list_prompts(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.prompt.read")?;
    Ok(Json(json!({ "items": plane.list_prompts() })))
}

async fn upsert_prompt(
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

async fn publish_prompt(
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

async fn delete_prompt(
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

#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
fn parse_time_bound(raw: Option<&str>, end_of_day: bool) -> Option<i64> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(ms) = raw.parse::<i64>() {
        return Some(ms);
    }
    if end_of_day {
        crate::day::parse_day_end_ms(raw)
    } else {
        crate::day::parse_day_start_ms(raw)
    }
}

fn telemetry_tenant_filter(query: QueryTenant) -> Option<String> {
    match query {
        QueryTenant::Unscoped => None,
        QueryTenant::Exact(tenant) | QueryTenant::SessionOrGlobal(tenant) => Some(tenant),
    }
}

async fn list_invocations(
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

#[derive(Debug, Deserialize)]
#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
struct UsageQuery {
    #[serde(default)]
    route: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default = "default_group_by")]
    group_by: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

fn default_group_by() -> String {
    "day".into()
}

async fn list_usage(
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

/// Route catalog + router for the AI Admin surface.
pub fn protected_routes(state: AiHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/ai/overview")
        .route(Method::GET, "/admin/ai/presets")
        .route(Method::GET, "/admin/ai/connections")
        .route(Method::POST, "/admin/ai/connections")
        .route(Method::PUT, "/admin/ai/connections")
        .route(Method::DELETE, "/admin/ai/connections/{id}")
        .route(Method::POST, "/admin/ai/connections/{id}/test")
        .route(Method::POST, "/admin/ai/connections/{id}/discover-models")
        .route(Method::GET, "/admin/ai/connections/{id}/credentials")
        .route(Method::POST, "/admin/ai/connections/{id}/credentials")
        .route(
            Method::DELETE,
            "/admin/ai/connections/{id}/credentials/{credential_id}",
        )
        .route(Method::GET, "/admin/ai/models")
        .route(Method::POST, "/admin/ai/models")
        .route(Method::PUT, "/admin/ai/models")
        .route(Method::DELETE, "/admin/ai/models/{id}")
        .route(Method::GET, "/admin/ai/routes")
        .route(Method::POST, "/admin/ai/routes")
        .route(Method::PUT, "/admin/ai/routes/{key}")
        .route(Method::DELETE, "/admin/ai/routes/{key}")
        .route(Method::POST, "/admin/ai/routes/{key}/resolve")
        .route(Method::GET, "/admin/ai/rate-limit-policies")
        .route(Method::POST, "/admin/ai/rate-limit-policies")
        .route(Method::PUT, "/admin/ai/rate-limit-policies/{id}")
        .route(Method::DELETE, "/admin/ai/rate-limit-policies/{id}")
        .route(Method::GET, "/admin/ai/budget-policies")
        .route(Method::POST, "/admin/ai/budget-policies")
        .route(Method::PUT, "/admin/ai/budget-policies/{id}")
        .route(Method::DELETE, "/admin/ai/budget-policies/{id}")
        .route(Method::GET, "/admin/ai/budget-status")
        .route(Method::GET, "/admin/ai/budget-alerts")
        .route(Method::GET, "/admin/ai/prompts")
        .route(Method::POST, "/admin/ai/prompts")
        .route(Method::DELETE, "/admin/ai/prompts/{key}")
        .route(
            Method::POST,
            "/admin/ai/prompts/{key}/versions/{version}/publish",
        )
        .route(Method::GET, "/admin/ai/invocations")
        .route(Method::GET, "/admin/ai/usage");

    let router = Router::new()
        .route("/admin/ai/overview", get(overview))
        .route("/admin/ai/presets", get(list_presets))
        .route(
            "/admin/ai/connections",
            get(list_connections)
                .post(upsert_connection)
                .put(upsert_connection),
        )
        .route("/admin/ai/connections/{id}", delete(delete_connection))
        .route("/admin/ai/connections/{id}/test", post(test_connection))
        .route(
            "/admin/ai/connections/{id}/discover-models",
            post(discover_connection_models),
        )
        .route(
            "/admin/ai/connections/{id}/credentials",
            get(list_credentials).post(upsert_credential),
        )
        .route(
            "/admin/ai/connections/{id}/credentials/{credential_id}",
            delete(delete_credential),
        )
        .route(
            "/admin/ai/models",
            get(list_models).post(upsert_model).put(upsert_model),
        )
        .route("/admin/ai/models/{id}", delete(delete_model))
        .route("/admin/ai/routes", get(list_routes).post(upsert_route))
        .route(
            "/admin/ai/routes/{key}",
            put(upsert_route).delete(delete_route),
        )
        .route("/admin/ai/routes/{key}/resolve", post(resolve_route))
        .route(
            "/admin/ai/rate-limit-policies",
            get(list_rate_limits).post(upsert_rate_limit),
        )
        .route(
            "/admin/ai/rate-limit-policies/{id}",
            put(upsert_rate_limit).delete(delete_rate_limit),
        )
        .route(
            "/admin/ai/budget-policies",
            get(list_budgets).post(upsert_budget),
        )
        .route(
            "/admin/ai/budget-policies/{id}",
            put(upsert_budget).delete(delete_budget),
        )
        .route("/admin/ai/budget-status", get(list_budget_status))
        .route("/admin/ai/budget-alerts", get(list_budget_alerts))
        .route("/admin/ai/prompts", get(list_prompts).post(upsert_prompt))
        .route("/admin/ai/prompts/{key}", delete(delete_prompt))
        .route(
            "/admin/ai/prompts/{key}/versions/{version}/publish",
            post(publish_prompt),
        )
        .route("/admin/ai/invocations", get(list_invocations))
        .route("/admin/ai/usage", get(list_usage))
        .with_state(state);

    RouterContribution::new(router, catalog)
}

/// Paths owned by the new AI Module (used by host contract tests).
pub fn owned_admin_paths() -> &'static [&'static str] {
    &[
        "/admin/ai/overview",
        "/admin/ai/presets",
        "/admin/ai/connections",
        "/admin/ai/models",
        "/admin/ai/routes",
        "/admin/ai/rate-limit-policies",
        "/admin/ai/budget-policies",
        "/admin/ai/budget-status",
        "/admin/ai/budget-alerts",
        "/admin/ai/prompts",
        "/admin/ai/invocations",
        "/admin/ai/usage",
    ]
}

pub fn build_http_state(input: AiModuleBuildInput) -> Result<AiHttpState, AiError> {
    let plane = if let Some(plane) = input.plane {
        plane
    } else {
        let plane = AdminPlane::shared_with_options(AdminPlaneOptions {
            live: input.snapshot,
            secrets: input.secret_store,
            #[cfg(feature = "postgres")]
            store: input.store,
            credential_pool: input.credential_pool,
            prompts: None,
            budget: None,
            http: None,
        });
        if let Some(seed) = input.bootstrap {
            if seed.contains_secret_material() {
                return Err(AiError::invalid_request(
                    "bootstrap seed must not contain secret material",
                ));
            }
            // Memory-only bootstrap for tests / pre-migrate; host applies PG seed after migrate.
            let candidate = seed.to_candidate()?;
            let _ = plane.replace_state(candidate, Vec::new(), Default::default())?;
        }
        plane
    };
    Ok(AiHttpState {
        gateway: input.gateway,
        plane,
        audit: input.audit,
        tenant_scoped: input.tenant_scoped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_match_requires_the_current_version() {
        assert_eq!(check_version(Some(2), Some(2)).unwrap(), ());
        assert!(matches!(
            check_version(Some(2), Some(3)),
            Err(WebError::Conflict(_))
        ));
        assert!(matches!(
            check_version(None, Some(1)),
            Err(WebError::Conflict(_))
        ));
        assert_eq!(check_version(Some(2), None).unwrap(), ());
    }

    #[test]
    fn if_match_parses_quoted_and_star_values() {
        assert_eq!(parse_if_match_value(Some("*")).unwrap(), None);
        assert_eq!(parse_if_match_value(Some("\"3\"")).unwrap(), Some(3));
        assert_eq!(parse_if_match_value(Some("4")).unwrap(), Some(4));
        assert!(parse_if_match_value(Some("abc")).is_err());
    }
}
