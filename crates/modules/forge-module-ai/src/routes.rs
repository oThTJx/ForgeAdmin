//! Admin HTTP routes contributed by `forge.module.ai`.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_model::{
    ModelDeployment, ProviderConnection, ProviderCredential, RateLimitPolicy, RouteDefinition,
    RouteResolver, SnapshotStore,
};
use forge_module_ai_api::{AiError, AiGateway, BillingScheme, OperationKind, RouteKey};
use forge_secret::{credential_vault_ref, SecretStore};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::admin_plane::{AdminPlane, CredentialView, PromptAdminRecord, PromptVersionView};
use crate::seed::AiBootstrapSeed;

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
    WebError::BadRequest(err.message().to_string())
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
    plane.upsert_connection(conn.clone()).map_err(map_ai)?;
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
    plane.delete_connection(&id).map_err(map_ai)?;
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
    let exists = plane.list_connections().iter().any(|c| c.id == id);
    if !exists {
        return Err(WebError::BadRequest("unknown connection".into()));
    }
    let creds = plane.list_credentials(&id);
    audit(&audit_sink, &user, "ai.connection.test", &id, json!({})).await?;
    Ok(Json(json!({
        "authentication": { "ok": !creds.is_empty(), "credential_count": creds.len() },
        "model_list": { "ok": true, "skipped": true },
        "generation": { "ok": true, "skipped": true },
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
    plane.upsert_deployment(body.clone()).map_err(map_ai)?;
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
    plane.delete_deployment(&id).map_err(map_ai)?;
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
    Json(body): Json<RouteDefinition>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.route.write")?;
    let key = body.key.as_str().to_string();
    plane.upsert_route(body.clone()).map_err(map_ai)?;
    audit(
        &audit_sink,
        &user,
        "ai.route.write",
        &key,
        json!({ "fields": ["targets", "requirements"] }),
    )
    .await?;
    Ok(Json(json!({ "item": body })))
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
    plane.delete_rate_limit(&id).map_err(map_ai)?;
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
    plane.delete_budget(&id).map_err(map_ai)?;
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
    plane.upsert_prompt(body.clone()).map_err(map_ai)?;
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

async fn list_invocations(user: CurrentUser) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.invocation.read")?;
    Ok(Json(json!({ "items": [] })))
}

async fn list_usage(user: CurrentUser) -> Result<Json<Value>, WebError> {
    require_perm(&user, "ai.usage.read")?;
    Ok(Json(json!({ "items": [] })))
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
            Method::PUT,
            "/admin/ai/connections/{id}/credentials/{credential_id}",
        )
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
        .route(
            "/admin/ai/connections/{id}/test",
            post(test_connection),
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
        .route(
            "/admin/ai/routes",
            get(list_routes).post(upsert_route),
        )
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
        .route(
            "/admin/ai/prompts",
            get(list_prompts).post(upsert_prompt),
        )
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

/// Legacy Purpose-policy paths that must not remain mounted when module-ai is on.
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
    let plane = AdminPlane::shared(input.snapshot, input.secret_store);
    if let Some(seed) = input.bootstrap {
        if seed.contains_secret_material() {
            return Err(AiError::invalid_request(
                "bootstrap seed must not contain secret material",
            ));
        }
        let candidate = seed.to_candidate()?;
        for conn in candidate.connections.values() {
            plane.upsert_connection(conn.clone())?;
        }
        for dep in candidate.deployments.values() {
            plane.upsert_deployment(dep.clone())?;
        }
        for policy in candidate.admission_policies.by_id.values() {
            plane.upsert_rate_limit(policy.id.clone(), policy.policy.clone(), None)?;
        }
        for policy in candidate.budget_policies.by_id.values() {
            plane.upsert_budget(policy.clone(), None)?;
        }
        for route in candidate.routes.all() {
            plane.upsert_route(route.clone())?;
        }
    }
    Ok(AiHttpState {
        gateway: input.gateway,
        plane,
        audit: input.audit,
    })
}

// Silence unused import warnings for types referenced mainly via JSON.
#[allow(dead_code)]
fn _type_anchors() {
    let _: Option<BillingScheme> = None;
    let _: Option<BTreeMap<String, PromptVersionView>> = None;
    let _: Option<CredentialView> = None;
}
