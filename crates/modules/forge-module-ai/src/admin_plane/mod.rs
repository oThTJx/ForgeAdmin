//! Admin control-plane used by HTTP handlers (and tests).
//!
//! Memory is the request-serving cache. With the `postgres` feature and a
//! [`ControlPlaneStore`], every mutation **persists first**, then updates memory,
//! then republishes the live [`SnapshotStore`] shared with the gateway. Persist
//! failure leaves memory untouched; republish failure after a durable write
//! re-hydrates from the store so Admin and gateway stay aligned.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use forge_budget::{
    compute_status, validate_policy, BudgetAlertRecord, BudgetLedger, BudgetPolicyError,
    BudgetPolicyRecord, BudgetStatusView,
};
use forge_model::{
    prompt_content_hash, summarize_effective_routes, validate_base_url, validate_prompt_draft,
    validate_prompt_variables, AdmissionPolicyRecord, AuthScheme, ControlPlaneCandidate,
    CredentialPool, ModelDeployment, ParameterOverrides, PresetRegistry, PromptMessageTemplate,
    PromptVariable, ProviderConnection, ProviderCredential, RateLimitPolicy, RouteDefinition,
    SnapshotStore,
};
use forge_model_providers::{
    list_openai_compatible_models, DiscoveredModel, EgressPolicy, GuardedHttpClient,
};
use forge_module_ai_api::{error_codes, AiError, BillingComponent, BillingScheme, OperationKind};
use forge_secret::{credential_vault_ref, SecretRef, SecretStore, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(feature = "postgres")]
use crate::store::ControlPlaneStore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialView {
    pub id: String,
    pub connection_id: String,
    pub label: String,
    pub priority: i32,
    pub weight: u32,
    pub enabled: bool,
    pub secret_present: bool,
    pub secret_ref: SecretRef,
    pub health: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooling_until_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_rate_limit_reason: Option<String>,
}

#[derive(Default, Clone)]
struct PlaneState {
    connections: BTreeMap<String, ProviderConnection>,
    connection_versions: BTreeMap<String, u64>,
    credentials: BTreeMap<String, ProviderCredential>,
    deployments: BTreeMap<String, ModelDeployment>,
    deployment_versions: BTreeMap<String, u64>,
    routes: Vec<RouteDefinition>,
    rate_limits: BTreeMap<String, AdmissionPolicyRecord>,
    budgets: BTreeMap<String, BudgetPolicyRecord>,
    prompts: BTreeMap<String, PromptAdminRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptAdminRecord {
    pub key: String,
    /// Operator-facing title. Key remains the durable id.
    pub display_name: String,
    pub active_version: Option<String>,
    #[serde(default)]
    pub variables: Vec<PromptVariable>,
    pub versions: Vec<PromptVersionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptVersionView {
    pub version_id: String,
    pub status: String,
    pub content_hash: String,
    pub messages: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoverModelsResult {
    pub connection_id: String,
    pub credential_id: String,
    pub auth: String,
    pub models: Vec<DiscoveredModelView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredModelView {
    pub id: String,
}

impl From<DiscoveredModel> for DiscoveredModelView {
    fn from(value: DiscoveredModel) -> Self {
        Self { id: value.id }
    }
}


mod lifecycle;
mod overview;
mod connections;
mod credentials;
mod deployments;
mod routes;
mod limits;
mod prompts;

#[derive(Clone)]
pub struct AdminPlane {
    state: Arc<Mutex<PlaneState>>,
    live: SnapshotStore,
    secrets: Arc<dyn SecretStore>,
    #[cfg(feature = "postgres")]
    store: Option<ControlPlaneStore>,
    credential_pool: Option<Arc<CredentialPool>>,
    prompts: Option<forge_model::SharedPromptStore>,
    budget: Option<Arc<dyn BudgetLedger>>,
    http: Arc<GuardedHttpClient>,
}

pub struct AdminPlaneOptions {
    pub live: SnapshotStore,
    pub secrets: Arc<dyn SecretStore>,
    #[cfg(feature = "postgres")]
    pub store: Option<ControlPlaneStore>,
    pub credential_pool: Option<Arc<CredentialPool>>,
    /// Live gateway prompt store; refreshed after publish when present.
    pub prompts: Option<forge_model::SharedPromptStore>,
    /// Reservation ledger shared with the gateway; powers status/alerts.
    pub budget: Option<Arc<dyn BudgetLedger>>,
    /// When set, overrides the default public-egress HTTP client (tests).
    pub http: Option<Arc<GuardedHttpClient>>,
}


fn now_unix_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn check_expected_version(current: Option<u64>, expected: Option<u64>) -> Result<(), AiError> {
    match expected {
        None => Ok(()),
        Some(expected) if current == Some(expected) => Ok(()),
        Some(_) => Err(AiError::new(
            error_codes::AI_VERSION_CONFLICT,
            "optimistic version conflict",
        )),
    }
}

fn map_policy_err(err: BudgetPolicyError) -> AiError {
    AiError::new(error_codes::AI_INVALID_REQUEST, err.to_string())
}

fn map_ledger_err(err: forge_budget::BudgetLedgerError) -> AiError {
    AiError::new(error_codes::AI_BUDGET_UNAVAILABLE, err.to_string())
}

/// Path-safe prompt key (`platform.assistant` style: lower-case, digits, `. _ -`).
fn validate_prompt_key(key: &str) -> Result<(), AiError> {
    validate_public_id("prompt", key, 128)
}

/// Lower-case public identifier used in URLs/ledgers (no slashes or spaces).
fn validate_public_id(kind: &str, value: &str, max_len: usize) -> Result<(), AiError> {
    let mut chars = value.chars();
    let valid = matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && value.len() <= max_len
        && chars.all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.' || c == '-'
        });
    if valid {
        Ok(())
    } else {
        Err(AiError::invalid_request(format!(
            "{kind} id must be 1-{max_len} lower-case letters, digits, `.`, `_` or `-`"
        )))
    }
}

fn validate_prompt_version_id(version_id: &str) -> Result<(), AiError> {
    validate_public_id("prompt version", version_id, 32)
}

const RESERVED_EXTRA_KEYS: &[&str] = &[
    "model",
    "messages",
    "input",
    "prompt",
    "stream",
    "tools",
    "response_format",
    "system",
    "temperature",
    "top_p",
    "seed",
    "stop",
    "max_tokens",
    "max_completion_tokens",
    "max_output_tokens",
    "reasoning",
    "reasoning_effort",
    "thinking",
    "enable_thinking",
    "authorization",
    "api_key",
    "x-api-key",
];

fn validate_deployment(dep: &ModelDeployment) -> Result<(), AiError> {
    validate_slug_id("deployment", &dep.id)?;
    if dep.alias.is_empty() {
        return Err(AiError::invalid_request("deployment alias is required"));
    }
    if dep.upstream_model.is_empty() {
        return Err(AiError::invalid_request("upstream model is required"));
    }
    if dep.endpoint.adapter_id.as_str().trim().is_empty() {
        return Err(AiError::invalid_request("adapter_id is required"));
    }
    let path = dep.endpoint.endpoint_path.trim();
    if !path.starts_with('/') || path.starts_with("//") || path.contains("://") {
        return Err(AiError::invalid_request(
            "endpoint_path must be a relative path starting with `/`",
        ));
    }
    validate_billing(dep.operation, &dep.billing)?;
    validate_overrides(&dep.default_params)
}

fn validate_slug_id(kind: &str, value: &str) -> Result<(), AiError> {
    let mut chars = value.chars();
    let valid = matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && value.len() <= 128
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err(AiError::invalid_request(format!(
            "{kind} id must be 1-128 lower-case letters, digits, `_` or `-`"
        )))
    }
}

fn validate_price(field: &str, value: f64) -> Result<(), AiError> {
    if !value.is_finite() || value < 0.0 {
        return Err(AiError::invalid_request(format!(
            "billing `{field}` must be a finite non-negative number"
        )));
    }
    Ok(())
}

fn token_component(scheme: &BillingScheme) -> bool {
    match scheme {
        BillingScheme::Tokens { .. } => true,
        BillingScheme::Hybrid(parts) => parts
            .iter()
            .any(|part| matches!(part, BillingComponent::Tokens { .. })),
        _ => false,
    }
}

fn unit_component(scheme: &BillingScheme, wanted: fn(&BillingComponent) -> bool) -> bool {
    match scheme {
        BillingScheme::Hybrid(parts) => parts.iter().any(wanted),
        BillingScheme::PerImage { .. } => wanted(&BillingComponent::PerImage {
            price_per_image: 0.0,
        }),
        BillingScheme::PerSecond { .. } => wanted(&BillingComponent::PerSecond {
            price_per_second: 0.0,
        }),
        BillingScheme::PerCharacter { .. } => wanted(&BillingComponent::PerCharacter {
            price_per_character: 0.0,
        }),
        BillingScheme::Tokens { .. } => wanted(&BillingComponent::Tokens {
            input_per_million: 0.0,
            output_per_million: 0.0,
        }),
    }
}

fn validate_billing(operation: OperationKind, scheme: &BillingScheme) -> Result<(), AiError> {
    match scheme {
        BillingScheme::Tokens {
            input_per_million,
            output_per_million,
            cached_input_per_million,
        } => {
            validate_price("input_per_million", *input_per_million)?;
            validate_price("output_per_million", *output_per_million)?;
            if let Some(value) = cached_input_per_million {
                validate_price("cached_input_per_million", *value)?;
            }
        }
        BillingScheme::PerImage { price_per_image } => {
            validate_price("price_per_image", *price_per_image)?;
        }
        BillingScheme::PerSecond { price_per_second } => {
            validate_price("price_per_second", *price_per_second)?;
        }
        BillingScheme::PerCharacter {
            price_per_character,
        } => {
            validate_price("price_per_character", *price_per_character)?;
        }
        BillingScheme::Hybrid(parts) => {
            if parts.is_empty() {
                return Err(AiError::invalid_request(
                    "hybrid billing needs at least one component",
                ));
            }
            for part in parts {
                match part {
                    BillingComponent::Tokens {
                        input_per_million,
                        output_per_million,
                    } => {
                        validate_price("input_per_million", *input_per_million)?;
                        validate_price("output_per_million", *output_per_million)?;
                    }
                    BillingComponent::PerImage { price_per_image } => {
                        validate_price("price_per_image", *price_per_image)?;
                    }
                    BillingComponent::PerSecond { price_per_second } => {
                        validate_price("price_per_second", *price_per_second)?;
                    }
                    BillingComponent::PerCharacter {
                        price_per_character,
                    } => {
                        validate_price("price_per_character", *price_per_character)?;
                    }
                }
            }
        }
    }
    let compatible = match operation {
        OperationKind::Chat | OperationKind::Embedding | OperationKind::Rerank => {
            token_component(scheme)
        }
        OperationKind::Translation => {
            unit_component(scheme, |part| {
                matches!(part, BillingComponent::PerCharacter { .. })
            }) || token_component(scheme)
        }
        OperationKind::TextToSpeech => unit_component(scheme, |part| {
            matches!(part, BillingComponent::PerCharacter { .. })
        }),
        OperationKind::ImageGeneration | OperationKind::ImageEdit => {
            unit_component(scheme, |part| {
                matches!(part, BillingComponent::PerImage { .. })
            })
        }
        OperationKind::SpeechToText | OperationKind::VideoGeneration | OperationKind::Realtime => {
            unit_component(scheme, |part| {
                matches!(part, BillingComponent::PerSecond { .. })
            })
        }
    };
    if !compatible {
        return Err(AiError::invalid_request(format!(
            "billing scheme does not report the usage `{}` needs",
            operation.as_str()
        )));
    }
    Ok(())
}

fn validate_overrides(params: &ParameterOverrides) -> Result<(), AiError> {
    if let Some(value) = params.temperature {
        if !value.is_finite() || !(0.0..=2.0).contains(&value) {
            return Err(AiError::invalid_request(
                "temperature must be between 0 and 2",
            ));
        }
    }
    if let Some(value) = params.top_p {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(AiError::invalid_request("top_p must be between 0 and 1"));
        }
    }
    if params.max_output_tokens == Some(0) {
        return Err(AiError::invalid_request("max_output_tokens must be > 0"));
    }
    if params.stop.iter().any(|stop| stop.trim().is_empty()) {
        return Err(AiError::invalid_request("stop sequences must not be empty"));
    }
    if let Some(reasoning) = &params.reasoning {
        match reasoning {
            Value::String(effort) => {
                if !matches!(effort.as_str(), "low" | "medium" | "high") {
                    return Err(AiError::invalid_request(
                        "reasoning effort must be low, medium or high",
                    ));
                }
            }
            Value::Object(map) => {
                if let Some(enabled) = map.get("enabled") {
                    if !enabled.is_boolean() {
                        return Err(AiError::invalid_request(
                            "reasoning.enabled must be a boolean",
                        ));
                    }
                }
                if let Some(effort) = map.get("effort") {
                    if !matches!(effort.as_str(), Some("low" | "medium" | "high")) {
                        return Err(AiError::invalid_request(
                            "reasoning.effort must be low, medium or high",
                        ));
                    }
                }
                if let Some(budget) = map.get("budget_tokens") {
                    if budget.as_u64().is_none_or(|value| value == 0) {
                        return Err(AiError::invalid_request(
                            "reasoning.budget_tokens must be a positive integer",
                        ));
                    }
                }
            }
            _ => {
                return Err(AiError::invalid_request(
                    "reasoning must be an effort string or an object",
                ));
            }
        }
    }
    if let Some(Value::Object(extra)) = &params.extra {
        for key in extra.keys() {
            if RESERVED_EXTRA_KEYS.contains(&key.as_str()) {
                return Err(AiError::invalid_request(format!(
                    "extra key `{key}` is reserved"
                )));
            }
        }
    } else if params.extra.as_ref().is_some_and(|value| !value.is_null()) {
        return Err(AiError::invalid_request("extra must be a JSON object"));
    }
    Ok(())
}
