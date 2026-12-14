//! Route catalog and deterministic resolution against a control-plane snapshot.

use std::collections::BTreeMap;

use forge_module_ai_api::{AiError, OperationKind, RouteKey};
use serde::{Deserialize, Serialize};

use crate::snapshot::{
    ConformanceState, ControlPlaneSnapshot, ModelDeployment, OperationCapabilities,
    ParameterOverrides,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RouteRequirements {
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub json_schema: bool,
    /// Required only when resolving for `AiGateway::stream`.
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub vision: bool,
    /// When true, `ContractFirst` deployments are eligible (chat/text only).
    /// Realtime/media still require [`ConformanceState::Passed`].
    #[serde(default)]
    pub allow_contract_first: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_context_window: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding_dimensions: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptBinding {
    pub prompt_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteTarget {
    pub deployment_id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub param_overrides: ParameterOverrides,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteDefinition {
    pub key: RouteKey,
    /// Operator-facing title. Key remains the durable id.
    pub display_name: String,
    pub operation: OperationKind,
    pub targets: Vec<RouteTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_binding: Option<PromptBinding>,
    #[serde(default)]
    pub requirements: RouteRequirements,
    #[serde(default)]
    pub params: ParameterOverrides,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission: Option<String>,
    /// Bound budget policy id; required for tenant-scoped calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_policy_id: Option<String>,
    pub version: u64,
    /// Optional tenant scope; `None` means global.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RouteCatalog {
    /// Global routes keyed by RouteKey string.
    pub global: BTreeMap<String, RouteDefinition>,
    /// Tenant overrides: tenant_id -> route_key -> definition.
    pub by_tenant: BTreeMap<String, BTreeMap<String, RouteDefinition>>,
}

impl RouteCatalog {
    pub fn insert_global(&mut self, route: RouteDefinition) {
        self.global.insert(route.key.as_str().to_string(), route);
    }

    pub fn insert_tenant(&mut self, tenant_id: impl Into<String>, route: RouteDefinition) {
        self.by_tenant
            .entry(tenant_id.into())
            .or_default()
            .insert(route.key.as_str().to_string(), route);
    }

    pub fn all(&self) -> impl Iterator<Item = &RouteDefinition> {
        self.global
            .values()
            .chain(self.by_tenant.values().flat_map(|m| m.values()))
    }
}

#[derive(Debug, Clone)]
pub struct RouteContext {
    pub route: RouteKey,
    pub request_operation: OperationKind,
    pub tenant_id: Option<String>,
    /// True when resolving for `AiGateway::stream`.
    pub streaming: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedTarget {
    pub deployment: ModelDeployment,
    pub param_overrides: ParameterOverrides,
}

#[derive(Debug, Clone)]
pub struct ResolvedRoute {
    pub route_key: RouteKey,
    pub definition_version: u64,
    pub operation: OperationKind,
    pub prompt_binding: Option<PromptBinding>,
    pub ordered_targets: Vec<ResolvedTarget>,
    pub requirements: RouteRequirements,
    pub params: ParameterOverrides,
    pub control_plane_version: u64,
    /// Bound rate-limit policy id from the route definition (if any).
    pub admission: Option<String>,
    /// Bound budget policy id from the route definition (if any).
    pub budget_policy_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouteResolveError {
    #[error(transparent)]
    Ai(#[from] AiError),
    #[error("no eligible deployment for route `{0}`")]
    NoEligible(String),
}

pub struct RouteResolver;

impl RouteResolver {
    pub fn resolve(
        snapshot: &ControlPlaneSnapshot,
        ctx: &RouteContext,
    ) -> Result<ResolvedRoute, RouteResolveError> {
        let definition = lookup_route(snapshot, &ctx.route, ctx.tenant_id.as_deref())
            .ok_or_else(|| RouteResolveError::Ai(AiError::route_not_found(&ctx.route)))?;

        if definition.operation != ctx.request_operation {
            return Err(RouteResolveError::Ai(AiError::route_kind_mismatch(
                ctx.route.clone(),
                definition.operation,
                ctx.request_operation,
            )));
        }

        let mut requirements = definition.requirements.clone();
        if !ctx.streaming {
            // invoke path ignores streaming capability requirements.
            requirements.streaming = false;
        }

        let mut ordered = Vec::new();
        for target in &definition.targets {
            if !target.enabled {
                continue;
            }
            let Some(deployment) = snapshot.deployments.get(&target.deployment_id) else {
                continue;
            };
            if !deployment.enabled {
                continue;
            }
            if deployment.operation != definition.operation {
                continue;
            }
            if !conformance_eligible(
                deployment.conformance,
                definition.operation,
                requirements.allow_contract_first,
            ) {
                continue;
            }
            if !capabilities_satisfy(&deployment.capabilities, &requirements, ctx.streaming) {
                continue;
            }
            ordered.push(ResolvedTarget {
                deployment: deployment.clone(),
                param_overrides: definition.params.merge(&target.param_overrides),
            });
        }

        if ordered.is_empty() {
            if requires_passed_conformance(definition.operation)
                && definition.targets.iter().any(|t| {
                    snapshot
                        .deployments
                        .get(&t.deployment_id)
                        .is_some_and(|d| d.conformance != ConformanceState::Passed)
                })
            {
                return Err(RouteResolveError::Ai(AiError::unsupported_operation(
                    definition.operation,
                )));
            }
            return Err(RouteResolveError::NoEligible(
                ctx.route.as_str().to_string(),
            ));
        }

        Ok(ResolvedRoute {
            route_key: ctx.route.clone(),
            definition_version: definition.version,
            operation: definition.operation,
            prompt_binding: definition.prompt_binding.clone(),
            ordered_targets: ordered,
            requirements,
            params: definition.params.clone(),
            control_plane_version: snapshot.version,
            admission: definition.admission.clone(),
            budget_policy_id: definition.budget_policy_id.clone(),
        })
    }
}

fn lookup_route<'a>(
    snapshot: &'a ControlPlaneSnapshot,
    route: &RouteKey,
    tenant_id: Option<&str>,
) -> Option<&'a RouteDefinition> {
    let key = route.as_str();
    if let Some(tenant) = tenant_id {
        if let Some(map) = snapshot.routes.by_tenant.get(tenant) {
            if let Some(def) = map.get(key) {
                return Some(def);
            }
        }
    }
    snapshot.routes.global.get(key)
}

fn requires_passed_conformance(op: OperationKind) -> bool {
    matches!(
        op,
        OperationKind::ImageGeneration
            | OperationKind::VideoGeneration
            | OperationKind::SpeechToText
            | OperationKind::TextToSpeech
            | OperationKind::Realtime
    )
}

pub(crate) fn conformance_eligible(
    state: ConformanceState,
    operation: OperationKind,
    allow_contract_first: bool,
) -> bool {
    if requires_passed_conformance(operation) {
        return state == ConformanceState::Passed;
    }
    match state {
        ConformanceState::Passed => true,
        ConformanceState::ContractFirst => allow_contract_first,
        ConformanceState::Unknown | ConformanceState::Failed => false,
    }
}

pub(crate) fn capabilities_satisfy(
    caps: &OperationCapabilities,
    req: &RouteRequirements,
    streaming_call: bool,
) -> bool {
    if req.tools && !caps.tools {
        return false;
    }
    if req.json_schema && !caps.json_schema {
        return false;
    }
    if streaming_call && req.streaming && !caps.streaming {
        return false;
    }
    if req.vision && !caps.vision {
        return false;
    }
    if let Some(min) = req.min_context_window {
        if caps.context_window < min {
            return false;
        }
    }
    if let Some(dims) = req.embedding_dimensions {
        if caps.embedding_dimensions != Some(dims) {
            return false;
        }
    }
    true
}
