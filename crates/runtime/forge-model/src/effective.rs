//! Forge-native “what is live right now” summary over RouteKeys.
//!
//! Unlike task-type matrices, this walks the control-plane route catalog and
//! applies the same [`RouteResolver`] rules the gateway uses.

use forge_module_ai_api::AiError;
use serde::{Deserialize, Serialize};

use crate::route::{RouteContext, RouteDefinition, RouteResolveError, RouteResolver};
use crate::snapshot::{ConformanceState, ControlPlaneSnapshot, ModelDeployment};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectiveRouteStatus {
    Ready,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveChainItem {
    pub deployment_id: String,
    pub alias: String,
    pub connection_id: String,
    pub upstream_model: String,
    pub conformance: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveConfiguredTarget {
    pub deployment_id: String,
    pub target_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conformance: Option<String>,
    pub deployment_present: bool,
    pub deployment_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectiveRouteRow {
    pub route: String,
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub status: EffectiveRouteStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<String>,
    pub eligible: Vec<EffectiveChainItem>,
    pub configured_targets: Vec<EffectiveConfiguredTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_policy_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission: Option<String>,
    pub route_version: u64,
}

/// Summarize every route in the live catalog with gateway-equivalent resolve.
pub fn summarize_effective_routes(snapshot: &ControlPlaneSnapshot) -> Vec<EffectiveRouteRow> {
    let mut rows: Vec<EffectiveRouteRow> = snapshot
        .routes
        .all()
        .map(|definition| summarize_one(snapshot, definition))
        .collect();
    rows.sort_by(|a, b| {
        a.route
            .cmp(&b.route)
            .then(a.tenant_id.cmp(&b.tenant_id))
            .then(a.operation.cmp(&b.operation))
    });
    rows
}

fn summarize_one(
    snapshot: &ControlPlaneSnapshot,
    definition: &RouteDefinition,
) -> EffectiveRouteRow {
    let configured_targets = definition
        .targets
        .iter()
        .map(|target| {
            let deployment = snapshot.deployments.get(&target.deployment_id);
            let excluded_reason = exclude_reason(definition, target.enabled, deployment);
            EffectiveConfiguredTarget {
                deployment_id: target.deployment_id.clone(),
                target_enabled: target.enabled,
                alias: deployment.map(|d| d.alias.clone()),
                connection_id: deployment.map(|d| d.connection_id.clone()),
                conformance: deployment.map(|d| conformance_str(d.conformance).to_string()),
                deployment_present: deployment.is_some(),
                deployment_enabled: deployment.map(|d| d.enabled).unwrap_or(false),
                excluded_reason,
            }
        })
        .collect();

    let resolved = RouteResolver::resolve(
        snapshot,
        &RouteContext {
            route: definition.key.clone(),
            request_operation: definition.operation,
            tenant_id: definition.tenant_id.clone(),
            streaming: false,
        },
    );

    match resolved {
        Ok(ok) => EffectiveRouteRow {
            route: definition.key.as_str().to_string(),
            operation: definition.operation.as_str().to_string(),
            tenant_id: definition.tenant_id.clone(),
            status: EffectiveRouteStatus::Ready,
            gap: None,
            eligible: ok
                .ordered_targets
                .iter()
                .map(|t| chain_item(&t.deployment))
                .collect(),
            configured_targets,
            prompt_key: ok.prompt_binding.as_ref().map(|p| p.prompt_key.clone()),
            budget_policy_id: ok.budget_policy_id.clone(),
            admission: ok.admission.clone(),
            route_version: ok.definition_version,
        },
        Err(err) => EffectiveRouteRow {
            route: definition.key.as_str().to_string(),
            operation: definition.operation.as_str().to_string(),
            tenant_id: definition.tenant_id.clone(),
            status: EffectiveRouteStatus::Blocked,
            gap: Some(gap_code(&err)),
            eligible: Vec::new(),
            configured_targets,
            prompt_key: definition
                .prompt_binding
                .as_ref()
                .map(|p| p.prompt_key.clone()),
            budget_policy_id: definition.budget_policy_id.clone(),
            admission: definition.admission.clone(),
            route_version: definition.version,
        },
    }
}

fn chain_item(deployment: &ModelDeployment) -> EffectiveChainItem {
    EffectiveChainItem {
        deployment_id: deployment.id.clone(),
        alias: deployment.alias.clone(),
        connection_id: deployment.connection_id.clone(),
        upstream_model: deployment.upstream_model.clone(),
        conformance: conformance_str(deployment.conformance).to_string(),
        enabled: deployment.enabled,
    }
}

fn conformance_str(state: ConformanceState) -> &'static str {
    match state {
        ConformanceState::Unknown => "unknown",
        ConformanceState::ContractFirst => "contract_first",
        ConformanceState::Passed => "passed",
        ConformanceState::Failed => "failed",
    }
}

fn exclude_reason(
    definition: &RouteDefinition,
    target_enabled: bool,
    deployment: Option<&ModelDeployment>,
) -> Option<String> {
    if !target_enabled {
        return Some("target_disabled".into());
    }
    let Some(deployment) = deployment else {
        return Some("missing_deployment".into());
    };
    if !deployment.enabled {
        return Some("deployment_disabled".into());
    }
    if deployment.operation != definition.operation {
        return Some("operation_mismatch".into());
    }
    if !crate::route::conformance_eligible(
        deployment.conformance,
        definition.operation,
        definition.requirements.allow_contract_first,
    ) {
        return Some("conformance".into());
    }
    if !crate::route::capabilities_satisfy(
        &deployment.capabilities,
        &definition.requirements,
        false,
    ) {
        return Some("capabilities".into());
    }
    None
}

fn gap_code(err: &RouteResolveError) -> String {
    match err {
        RouteResolveError::NoEligible(_) => "no_eligible".into(),
        RouteResolveError::Ai(err) => classify_ai_gap(err),
    }
}

fn classify_ai_gap(err: &AiError) -> String {
    let code = err.code();
    if code.contains("ROUTE_NOT_FOUND") || code.contains("route_not_found") {
        return "route_not_found".into();
    }
    if code.contains("KIND") || code.contains("UNSUPPORTED") {
        return "conformance_or_kind".into();
    }
    code.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::{RouteRequirements, RouteTarget};
    use crate::snapshot::{
        ControlPlaneCandidate, EndpointBinding, HttpMethod, OperationCapabilities,
        ParameterOverrides, ProviderConnection, SnapshotStore,
    };
    use forge_module_ai_api::{AdapterId, BillingScheme, OperationKind, RouteKey};

    fn chat_dep(id: &str) -> ModelDeployment {
        ModelDeployment {
            id: id.into(),
            alias: id.into(),
            connection_id: "c1".into(),
            upstream_model: "gpt".into(),
            operation: OperationKind::Chat,
            enabled: true,
            endpoint: EndpointBinding {
                adapter_id: AdapterId::new("openai_chat"),
                endpoint_path: "/chat/completions".into(),
                method: HttpMethod::Post,
                stream_path: None,
            },
            capabilities: OperationCapabilities::default(),
            billing: BillingScheme::Tokens {
                input_per_million: 1.0,
                output_per_million: 1.0,
                cached_input_per_million: None,
            },
            default_params: ParameterOverrides::default(),
            conformance: ConformanceState::Passed,
        }
    }

    #[test]
    fn summarizes_ready_and_blocked_routes() {
        let mut candidate = ControlPlaneCandidate::default();
        candidate.connections.insert(
            "c1".into(),
            ProviderConnection {
                id: "c1".into(),
                preset_id: None,
                display_name: "C1".into(),
                base_url: "https://example.test".into(),
                enabled: true,
            },
        );
        candidate
            .deployments
            .insert("d_ok".into(), chat_dep("d_ok"));
        let mut blocked_dep = chat_dep("d_block");
        blocked_dep.conformance = ConformanceState::Failed;
        candidate.deployments.insert("d_block".into(), blocked_dep);
        candidate.routes.insert_global(RouteDefinition {
            key: RouteKey::parse("demo.ready").unwrap(),
            display_name: "demo.ready".into(),
            operation: OperationKind::Chat,
            targets: vec![RouteTarget {
                deployment_id: "d_ok".into(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            }],
            prompt_binding: None,
            requirements: RouteRequirements::default(),
            params: ParameterOverrides::default(),
            admission: None,
            budget_policy_id: None,
            version: 1,
            tenant_id: None,
        });
        candidate.routes.insert_global(RouteDefinition {
            key: RouteKey::parse("demo.blocked").unwrap(),
            display_name: "demo.blocked".into(),
            operation: OperationKind::Chat,
            targets: vec![RouteTarget {
                deployment_id: "d_block".into(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            }],
            prompt_binding: None,
            requirements: RouteRequirements::default(),
            params: ParameterOverrides::default(),
            admission: None,
            budget_policy_id: None,
            version: 1,
            tenant_id: None,
        });
        let snap = SnapshotStore::empty()
            .build_and_publish(candidate)
            .expect("snapshot");
        let rows = summarize_effective_routes(&snap);
        assert_eq!(rows.len(), 2);
        let ready = rows.iter().find(|r| r.route == "demo.ready").unwrap();
        assert_eq!(ready.status, EffectiveRouteStatus::Ready);
        assert_eq!(ready.eligible.len(), 1);
        let blocked = rows.iter().find(|r| r.route == "demo.blocked").unwrap();
        assert_eq!(blocked.status, EffectiveRouteStatus::Blocked);
        assert_eq!(blocked.gap.as_deref(), Some("no_eligible"));
        assert_eq!(
            blocked.configured_targets[0].excluded_reason.as_deref(),
            Some("conformance")
        );
    }
}
