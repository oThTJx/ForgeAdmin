//! Admin HTTP routes contributed by `forge.module.ai`.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_model::{
    validate_base_url, CredentialPool, ModelDeployment, ProviderConnection, ProviderCredential,
    RateLimitPolicy, RouteDefinition, RouteResolver, SnapshotStore,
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

pub type SharedAiGateway = Arc<dyn AiGateway>;
pub type SharedAdminPlane = Arc<AdminPlane>;

#[derive(Clone)]
pub struct AiHttpState {
    pub gateway: SharedAiGateway,
    pub plane: SharedAdminPlane,
    pub audit: SharedAudit,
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

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

fn map_ai(err: AiError) -> WebError {
    if err.code() == forge_module_ai_api::error_codes::AI_VERSION_CONFLICT {
        return WebError::Conflict("version_conflict".into());
    }
    WebError::BadRequest(err.message().to_string())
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
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    Ok(Json(plane.overview()))
}

async fn list_connections(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.read")?;
    Ok(Json(json!({ "items": plane.list_connections() })))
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
    Json(body): Json<ConnectionBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    let conn = ProviderConnection {
        id: body.id.clone(),
        preset_id: body.preset_id,
        display_name: body.display_name,
        base_url: body.base_url,
        enabled: body.enabled,
    };
    plane
        .upsert_connection(conn.clone())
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
    Ok(Json(json!({ "item": conn })))
}

async fn delete_connection(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
    plane.delete_connection(&id).await.map_err(map_ai)?;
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
    Path(connection_id): Path<String>,
    Json(body): Json<CredentialBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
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
        }
    })))
}

async fn delete_credential(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Path((connection_id, credential_id)): Path<(String, String)>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.connection.write")?;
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
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.test")?;
    let conn = plane
        .list_connections()
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| WebError::BadRequest("unknown connection".into()))?;
    let creds = plane.list_credentials(&id).await.map_err(map_ai)?;
    let with_secret = creds.iter().filter(|c| c.secret_present).count();

    // Spec §5.7: never claim authentication success from secret presence alone.
    // Live provider auth / model_list / generation remain explicitly skipped until
    // a bounded live probe is wired; egress URL validation is the only active check.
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

    audit(
        &audit_sink,
        &user,
        "ai.connection.test",
        &id,
        json!({
            "egress_ok": egress.get("ok").and_then(|v| v.as_bool()),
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
        "model_list": {
            "ok": Value::Null,
            "skipped": true,
            "reason": "live model discovery not enabled",
        },
        "generation": {
            "ok": Value::Null,
            "skipped": true,
            "reason": "live generation probe not enabled",
        },
    })))
}

async fn list_models(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.model.read")?;
    Ok(Json(json!({ "items": plane.list_deployments() })))
}

async fn upsert_model(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Json(body): Json<ModelDeployment>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.model.write")?;
    let id = body.id.clone();
    plane
        .upsert_deployment(body.clone())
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
    Ok(Json(json!({ "item": body })))
}

async fn delete_model(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.model.write")?;
    plane.delete_deployment(&id).await.map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.model.delete", &id, json!({})).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn list_routes(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.route.read")?;
    Ok(Json(json!({ "items": plane.list_routes() })))
}

async fn upsert_route(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    headers: http::HeaderMap,
    Json(body): Json<RouteDefinition>,
) -> Result<axum::response::Response, WebError> {
    require_perm(&user, "ai.route.write")?;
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
    Path(key): Path<String>,
    Query(q): Query<RouteDeleteQuery>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.route.write")?;
    plane
        .delete_route(&key, q.tenant_id.as_deref())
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
    Json(body): Json<ResolveBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.route.read")?;
    let route = RouteKey::parse(&body.route).map_err(|e| WebError::BadRequest(e.to_string()))?;
    let operation = body
        .operation
        .as_deref()
        .map(|s| serde_json::from_value::<OperationKind>(Value::String(s.into())))
        .transpose()
        .map_err(|e| WebError::BadRequest(e.to_string()))?
        .unwrap_or(OperationKind::Chat);
    let snap = plane.live().live();
    let resolved = RouteResolver::resolve(
        &snap,
        &forge_model::RouteContext {
            route,
            request_operation: operation,
            tenant_id: body.tenant_id,
            streaming: false,
        },
    )
    .map_err(|e| WebError::BadRequest(e.to_string()))?;
    Ok(Json(json!({
        "control_plane_version": resolved.control_plane_version,
        "route_version": resolved.definition_version,
        "targets": resolved.ordered_targets.iter().map(|t| json!({
            "deployment_id": t.deployment.id,
            "connection_id": t.deployment.connection_id,
            "upstream_model": t.deployment.upstream_model,
            "adapter": t.deployment.endpoint.adapter_id.as_str(),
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
    Json(body): Json<RateLimitBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.rate_limit.write")?;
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
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.rate_limit.write")?;
    plane.delete_rate_limit(&id).await.map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.rate_limit.delete", &id, json!({})).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn list_budgets(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.budget.read")?;
    Ok(Json(json!({ "items": plane.list_budgets() })))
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
    Json(body): Json<BudgetBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.budget.write")?;
    let id = body.record.id.clone();
    let record = plane
        .upsert_budget(body.record, body.expected_version)
        .await
        .map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.budget.write", &id, json!({})).await?;
    Ok(Json(json!({ "item": record })))
}

async fn delete_budget(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.budget.write")?;
    plane.delete_budget(&id).await.map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.budget.delete", &id, json!({})).await?;
    Ok(Json(json!({ "ok": true })))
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
    Json(body): Json<PromptAdminRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.prompt.write")?;
    let key = body.key.clone();
    plane.upsert_prompt(body.clone()).await.map_err(map_ai)?;
    audit(&audit_sink, &user, "ai.prompt.write", &key, json!({})).await?;
    Ok(Json(json!({ "item": body })))
}

async fn publish_prompt(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    State(audit_sink): State<SharedAudit>,
    Path((key, version)): Path<(String, String)>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.prompt.publish")?;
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

#[derive(Debug, Deserialize)]
struct InvocationQuery {
    #[serde(default)]
    route: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default = "default_limit")]
    limit: i64,
    #[serde(default)]
    offset: i64,
}

fn default_limit() -> i64 {
    50
}

fn parse_unix_ms(raw: Option<&str>) -> Option<i64> {
    let raw = raw?;
    if let Ok(n) = raw.parse::<i64>() {
        return Some(n);
    }
    None
}

async fn list_invocations(
    user: CurrentUser,
    State(plane): State<SharedAdminPlane>,
    Query(q): Query<InvocationQuery>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.invocation.read")?;
    #[cfg(feature = "postgres")]
    {
        let items = plane
            .list_invocations(
                q.route.as_deref(),
                q.tenant_id.as_deref(),
                q.status.as_deref(),
                parse_unix_ms(q.from.as_deref()),
                parse_unix_ms(q.to.as_deref()),
                q.limit,
                q.offset,
            )
            .await
            .map_err(map_ai)?;
        Ok(Json(json!({ "items": items })))
    }
    #[cfg(not(feature = "postgres"))]
    {
        let _ = (plane, q);
        Ok(Json(json!({ "items": [] })))
    }
}

#[derive(Debug, Deserialize)]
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
    Query(q): Query<UsageQuery>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.usage.read")?;
    #[cfg(feature = "postgres")]
    {
        let items = plane
            .list_usage(
                q.route.as_deref(),
                q.tenant_id.as_deref(),
                &q.group_by,
                q.from.as_deref(),
                q.to.as_deref(),
            )
            .await
            .map_err(map_ai)?;
        Ok(Json(json!({ "items": items })))
    }
    #[cfg(not(feature = "postgres"))]
    {
        let _ = (plane, q);
        Ok(Json(json!({ "items": [] })))
    }
}

/// Route catalog + router for the AI Admin surface.
pub fn protected_routes(state: AiHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/ai/overview")
        .route(Method::GET, "/admin/ai/connections")
        .route(Method::POST, "/admin/ai/connections")
        .route(Method::PUT, "/admin/ai/connections")
        .route(Method::DELETE, "/admin/ai/connections/{id}")
        .route(Method::POST, "/admin/ai/connections/{id}/test")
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
        .route(Method::GET, "/admin/ai/prompts")
        .route(Method::POST, "/admin/ai/prompts")
        .route(
            Method::POST,
            "/admin/ai/prompts/{key}/versions/{version}/publish",
        )
        .route(Method::GET, "/admin/ai/invocations")
        .route(Method::GET, "/admin/ai/usage");

    let router = Router::new()
        .route("/admin/ai/overview", get(overview))
        .route(
            "/admin/ai/connections",
            get(list_connections)
                .post(upsert_connection)
                .put(upsert_connection),
        )
        .route("/admin/ai/connections/{id}", delete(delete_connection))
        .route("/admin/ai/connections/{id}/test", post(test_connection))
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
        .route("/admin/ai/prompts", get(list_prompts).post(upsert_prompt))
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
        "/admin/ai/connections",
        "/admin/ai/models",
        "/admin/ai/routes",
        "/admin/ai/rate-limit-policies",
        "/admin/ai/budget-policies",
        "/admin/ai/prompts",
        "/admin/ai/invocations",
        "/admin/ai/usage",
    ]
}

/// Retired Admin paths that must not remain mounted after AI cutover.
pub fn legacy_admin_paths() -> &'static [&'static str] {
    &[
        "/admin/ai/policy",
        "/admin/ai/providers",
        "/admin/ai/routing",
        "/admin/ai/resolve",
        "/admin/ai/reset",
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
