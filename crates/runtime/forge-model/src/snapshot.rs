//! Immutable control-plane snapshot and atomic HotSwap assembly.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use forge_budget::BudgetPolicyCatalog;
use forge_kernel::HotSwap;
use forge_module_ai_api::{AdapterId, BillingScheme, OperationKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::route::{PromptBinding, RouteCatalog};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderConnection {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    pub display_name: String,
    pub base_url: String,
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointBinding {
    pub adapter_id: AdapterId,
    pub endpoint_path: String,
    pub method: HttpMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct OperationCapabilities {
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub json_schema: bool,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub context_window: u32,
    #[serde(default)]
    pub max_output_tokens: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding_dimensions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerank_max_docs: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConformanceState {
    #[default]
    Unknown,
    Passed,
    Failed,
    ContractFirst,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDeployment {
    pub id: String,
    pub alias: String,
    pub connection_id: String,
    pub upstream_model: String,
    pub operation: OperationKind,
    #[serde(default)]
    pub enabled: bool,
    pub endpoint: EndpointBinding,
    #[serde(default)]
    pub capabilities: OperationCapabilities,
    pub billing: BillingScheme,
    #[serde(default)]
    pub default_params: ParameterOverrides,
    #[serde(default)]
    pub conformance: ConformanceState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ParameterOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
    /// Normalized thinking control, e.g. `{ "enabled": true, "effort": "medium" }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

/// Empty overrides for adapter call sites that do not resolve a route target.
pub const EMPTY_PARAMETER_OVERRIDES: ParameterOverrides = ParameterOverrides {
    temperature: None,
    top_p: None,
    seed: None,
    max_output_tokens: None,
    stop: Vec::new(),
    reasoning: None,
    extra: None,
};

impl ParameterOverrides {
    pub fn merge(&self, over: &Self) -> Self {
        Self {
            temperature: over.temperature.or(self.temperature),
            top_p: over.top_p.or(self.top_p),
            seed: over.seed.or(self.seed),
            max_output_tokens: over.max_output_tokens.or(self.max_output_tokens),
            stop: if over.stop.is_empty() {
                self.stop.clone()
            } else {
                over.stop.clone()
            },
            reasoning: over.reasoning.clone().or_else(|| self.reasoning.clone()),
            extra: merge_extra_objects(&self.extra, &over.extra),
        }
    }
}

fn merge_extra_objects(base: &Option<Value>, over: &Option<Value>) -> Option<Value> {
    match (base, over) {
        (Some(Value::Object(base_map)), Some(Value::Object(over_map))) => {
            let mut out = base_map.clone();
            for (key, value) in over_map {
                out.insert(key.clone(), value.clone());
            }
            Some(Value::Object(out))
        }
        (_, Some(top)) => Some(top.clone()),
        (base, None) => base.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PromptCatalog {
    pub by_key: BTreeMap<String, PromptRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptRecord {
    pub key: String,
    pub active_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AdmissionPolicyCatalog {
    pub by_id: BTreeMap<String, AdmissionPolicyRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdmissionPolicyRecord {
    pub id: String,
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub policy: crate::preset::RateLimitPolicy,
}

#[derive(Debug, Clone)]
pub struct ControlPlaneSnapshot {
    pub version: u64,
    pub connections: Arc<BTreeMap<String, ProviderConnection>>,
    pub deployments: Arc<BTreeMap<String, ModelDeployment>>,
    pub routes: Arc<RouteCatalog>,
    pub prompts: Arc<PromptCatalog>,
    pub admission_policies: Arc<AdmissionPolicyCatalog>,
    pub budget_policies: Arc<BudgetPolicyCatalog>,
}

#[derive(Debug, Clone, Default)]
pub struct ControlPlaneCandidate {
    pub connections: BTreeMap<String, ProviderConnection>,
    pub deployments: BTreeMap<String, ModelDeployment>,
    pub routes: RouteCatalog,
    pub prompts: PromptCatalog,
    pub admission_policies: AdmissionPolicyCatalog,
    pub budget_policies: BudgetPolicyCatalog,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotError {
    #[error("unknown connection `{0}`")]
    UnknownConnection(String),
    #[error("unknown deployment `{0}`")]
    UnknownDeployment(String),
    #[error("unknown prompt `{0}`")]
    UnknownPrompt(String),
    #[error("unknown admission policy `{0}`")]
    UnknownAdmissionPolicy(String),
    #[error("unknown budget policy `{0}`")]
    UnknownBudgetPolicy(String),
    #[error("invalid budget policy: {0}")]
    InvalidBudgetPolicy(String),
    #[error("budget policy `{0}` scope conflicts with route")]
    BudgetPolicyScopeMismatch(String),
    #[error("deployment `{0}` operation mismatch with route")]
    DeploymentOperationMismatch(String),
    #[error("duplicate route target `{0}`")]
    DuplicateTarget(String),
    #[error("route `{0}` has no targets")]
    EmptyTargets(String),
}

pub type SharedControlPlane = Arc<HotSwap<ControlPlaneSnapshot>>;

#[derive(Clone)]
pub struct SnapshotStore {
    live: SharedControlPlane,
}

impl SnapshotStore {
    pub fn new(initial: ControlPlaneSnapshot) -> Self {
        Self {
            live: HotSwap::shared(Arc::new(initial)),
        }
    }

    pub fn empty() -> Self {
        Self::new(ControlPlaneSnapshot {
            version: 0,
            connections: Arc::new(BTreeMap::new()),
            deployments: Arc::new(BTreeMap::new()),
            routes: Arc::new(RouteCatalog::default()),
            prompts: Arc::new(PromptCatalog::default()),
            admission_policies: Arc::new(AdmissionPolicyCatalog::default()),
            budget_policies: Arc::new(BudgetPolicyCatalog::default()),
        })
    }

    pub fn live(&self) -> Arc<ControlPlaneSnapshot> {
        self.live.get()
    }

    pub fn shared(&self) -> SharedControlPlane {
        self.live.clone()
    }

    pub fn build(
        &self,
        candidate: ControlPlaneCandidate,
    ) -> Result<ControlPlaneSnapshot, SnapshotError> {
        validate_candidate(&candidate)?;
        let current = self.live();
        Ok(ControlPlaneSnapshot {
            version: current.version.saturating_add(1),
            connections: Arc::new(candidate.connections),
            deployments: Arc::new(candidate.deployments),
            routes: Arc::new(candidate.routes),
            prompts: Arc::new(candidate.prompts),
            admission_policies: Arc::new(candidate.admission_policies),
            budget_policies: Arc::new(candidate.budget_policies),
        })
    }

    pub fn publish(&self, snapshot: ControlPlaneSnapshot) {
        self.live.replace(Arc::new(snapshot));
    }

    pub fn build_and_publish(
        &self,
        candidate: ControlPlaneCandidate,
    ) -> Result<ControlPlaneSnapshot, SnapshotError> {
        let built = self.build(candidate)?;
        self.publish(built.clone());
        Ok(built)
    }
}

fn validate_candidate(candidate: &ControlPlaneCandidate) -> Result<(), SnapshotError> {
    candidate
        .budget_policies
        .validate()
        .map_err(|err| SnapshotError::InvalidBudgetPolicy(err.to_string()))?;
    for deployment in candidate.deployments.values() {
        if !candidate
            .connections
            .contains_key(&deployment.connection_id)
        {
            return Err(SnapshotError::UnknownConnection(
                deployment.connection_id.clone(),
            ));
        }
    }

    for route in candidate.routes.all() {
        if route.targets.is_empty() {
            return Err(SnapshotError::EmptyTargets(route.key.as_str().to_string()));
        }
        let mut seen = BTreeSet::new();
        for target in &route.targets {
            if !seen.insert(target.deployment_id.clone()) {
                return Err(SnapshotError::DuplicateTarget(target.deployment_id.clone()));
            }
            let Some(deployment) = candidate.deployments.get(&target.deployment_id) else {
                return Err(SnapshotError::UnknownDeployment(
                    target.deployment_id.clone(),
                ));
            };
            if deployment.operation != route.operation {
                return Err(SnapshotError::DeploymentOperationMismatch(
                    deployment.id.clone(),
                ));
            }
        }
        if let Some(binding) = &route.prompt_binding {
            if !candidate.prompts.by_key.contains_key(&binding.prompt_key) {
                return Err(SnapshotError::UnknownPrompt(binding.prompt_key.clone()));
            }
        }
        if let Some(policy) = &route.admission {
            if !candidate.admission_policies.by_id.contains_key(policy) {
                return Err(SnapshotError::UnknownAdmissionPolicy(policy.clone()));
            }
        }
        if let Some(policy_id) = &route.budget_policy_id {
            let Some(policy) = candidate.budget_policies.by_id.get(policy_id) else {
                return Err(SnapshotError::UnknownBudgetPolicy(policy_id.clone()));
            };
            if policy
                .scope
                .tenant_id
                .as_deref()
                .is_some_and(|t| route.tenant_id.as_deref() != Some(t))
                || policy
                    .scope
                    .route
                    .as_deref()
                    .is_some_and(|r| r != route.key.as_str())
            {
                return Err(SnapshotError::BudgetPolicyScopeMismatch(policy_id.clone()));
            }
        }
    }
    Ok(())
}

pub fn prompt_binding(key: impl Into<String>) -> PromptBinding {
    PromptBinding {
        prompt_key: key.into(),
        version: None,
    }
}
