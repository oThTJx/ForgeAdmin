//! Typed Admin DTOs for the AI module's HTTP surface.
//!
//! These are response/request contracts, not control-plane records: keep the
//! wire shape explicit here instead of assembling ad-hoc `serde_json::Value`
//! maps in route handlers.

use std::collections::BTreeMap;

use forge_model::{PresetEndpoint, PromptSnapshot, RateLimitPolicy};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct AiItemsResponse<T> {
    pub items: Vec<T>,
}

impl<T> From<Vec<T>> for AiItemsResponse<T> {
    fn from(items: Vec<T>) -> Self {
        Self { items }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AiItemResponse<T> {
    pub item: T,
}

impl<T> From<T> for AiItemResponse<T> {
    fn from(item: T) -> Self {
        Self { item }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct AiOkResponse {
    pub ok: bool,
}

impl AiOkResponse {
    pub const fn success() -> Self {
        Self { ok: true }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AiCredentialView {
    pub id: String,
    pub connection_id: String,
    pub label: String,
    pub priority: i32,
    pub weight: u32,
    pub enabled: bool,
    pub secret_present: bool,
    pub health: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooling_until_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_rate_limit_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AiPresetEndpoint {
    pub adapter_id: String,
    pub endpoint_path: String,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_path: Option<String>,
}

impl From<&PresetEndpoint> for AiPresetEndpoint {
    fn from(endpoint: &PresetEndpoint) -> Self {
        Self {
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
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AiProviderPresetView {
    pub id: String,
    pub version: u32,
    pub display_name: String,
    pub auth: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docs_url: Option<String>,
    pub operation_defaults: BTreeMap<String, AiPresetEndpoint>,
    pub rate_limit_defaults: BTreeMap<String, RateLimitPolicy>,
    pub suggested_operations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AiAttemptView {
    pub index: u32,
    pub deployment_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    pub admission_scope: String,
    pub admission_decision: String,
    pub rate_delayed_ms: u64,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    pub latency_ms: u64,
    pub outcome_unknown: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AiInvocationUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub media_units: u64,
    pub cost_micros: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiInvocationView {
    pub id: String,
    pub request_id: String,
    pub route: String,
    pub operation: String,
    pub control_plane_version: u64,
    pub route_version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_snapshot: Option<PromptSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    pub cost_micros: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish_reason: Option<String>,
    pub created_at: String,
    pub created_at_unix_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at_unix_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deployment_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admission_decision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_delayed_ms: Option<u64>,
    pub outcome_unknown: bool,
    pub attempts: Vec<AiAttemptView>,
    pub usage: AiInvocationUsage,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiInvocationListResponse {
    pub items: Vec<AiInvocationView>,
    pub total: u64,
    pub page: u64,
    #[serde(rename = "pageSize")]
    pub page_size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiUsageSource {
    Invocation,
    DailyRollup,
    Mixed,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AiUsageBucket {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bucket: Option<String>,
    pub group_by: String,
    pub invocations: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub media_units: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiUsageListResponse {
    pub items: Vec<AiUsageBucket>,
    pub source: AiUsageSource,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiRateLimitPolicyView {
    pub id: String,
    pub version: u64,
    #[serde(flatten)]
    pub policy: RateLimitPolicy,
}

impl From<forge_model::AdmissionPolicyRecord> for AiRateLimitPolicyView {
    fn from(record: forge_model::AdmissionPolicyRecord) -> Self {
        Self {
            id: record.id,
            version: record.version,
            policy: record.policy,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AiRateLimitPolicyBody {
    pub id: String,
    #[serde(flatten)]
    pub policy: RateLimitPolicy,
    #[serde(default)]
    pub expected_version: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiEgressProbe {
    pub ok: bool,
    pub skipped: bool,
    pub base_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiProbeStatus {
    pub ok: Option<bool>,
    pub skipped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secrets_present: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiConnectionTestResponse {
    pub authentication: AiProbeStatus,
    pub egress: AiEgressProbe,
    pub model_list: AiProbeStatus,
    pub generation: AiProbeStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiResolvedTarget {
    pub deployment_id: String,
    pub alias: String,
    pub connection_id: String,
    pub upstream_model: String,
    pub adapter: String,
    pub conformance: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiRouteResolution {
    pub control_plane_version: u64,
    pub route_version: u64,
    pub operation: String,
    pub targets: Vec<AiResolvedTarget>,
}
