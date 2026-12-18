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

mod overview;
mod connections;
mod credentials;
mod models;
mod routes;
mod limits;
mod prompts;
mod usage;

use overview::*;
use connections::*;
use credentials::*;
use models::*;
use routes::*;
use limits::*;
use prompts::*;
use usage::*;

pub type SharedAiGateway = Arc<dyn AiGateway>;
pub type SharedAdminPlane = Arc<AdminPlane>;

#[derive(Clone)]
pub struct AiHttpState {
    pub gateway: SharedAiGateway,
    pub plane: SharedAdminPlane,
    pub audit: SharedAudit,
    /// Host `FORGE_TENANT_MODE=multi` closed at assemble time.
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
    /// Mirror of host `FORGE_TENANT_MODE=multi`.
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

/// Extractable host tenancy flag (`FORGE_TENANT_MODE=multi` → true).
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



#[derive(Debug, Deserialize)]
struct ConnectionBody {
    id: String,
    #[serde(default)]
    data_scope: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    tenant_product_id: Option<String>,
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










#[derive(Debug, Deserialize)]
struct RouteDeleteQuery {
    #[serde(default)]
    tenant_id: Option<String>,
}


#[derive(Debug, Deserialize)]
struct ResolveBody {
    route: String,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    operation: Option<String>,
}



#[derive(Debug, Deserialize)]
struct RateLimitBody {
    id: String,
    policy: RateLimitPolicy,
    #[serde(default)]
    expected_version: Option<u64>,
}




#[derive(Debug, Deserialize)]
struct BudgetBody {
    #[serde(flatten)]
    record: forge_model::BudgetPolicyRecord,
    #[serde(default)]
    expected_version: Option<u64>,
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
