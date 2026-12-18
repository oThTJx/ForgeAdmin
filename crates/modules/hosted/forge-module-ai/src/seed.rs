//! Code-owned AI control-plane bootstrap seeds (no secrets).

#[cfg(feature = "postgres")]
use forge_model::SnapshotStore;
use forge_model::{
    BudgetPolicyRecord, BudgetWindow, ConformanceState, ControlPlaneCandidate, EndpointBinding,
    HttpMethod, ModelDeployment, OperationCapabilities, ParameterOverrides, ProviderConnection,
    RateLimitPolicy, RouteDefinition, RouteRequirements, RouteTarget,
};
use forge_module_ai_api::{AdapterId, AiError, BillingScheme, OperationKind, RouteKey};
use serde::{Deserialize, Serialize};

#[cfg(feature = "postgres")]
use crate::store::ControlPlaneStore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiBootstrapSeed {
    pub id: String,
    pub version: u32,
    pub connections: Vec<ProviderConnection>,
    pub deployments: Vec<ModelDeployment>,
    pub routes: Vec<RouteDefinition>,
    pub prompts: Vec<SeedPrompt>,
    pub rate_limit_policies: Vec<SeedRateLimitPolicy>,
    pub budget_policies: Vec<BudgetPolicyRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeedPrompt {
    pub key: String,
    pub display_name: String,
    pub active_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeedRateLimitPolicy {
    pub id: String,
    pub policy: RateLimitPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedReport {
    pub applied: bool,
    pub seed_id: String,
    pub seed_version: u32,
    pub reason: String,
}

impl AiBootstrapSeed {
    /// Default local/CI seed — connections reference SecretRef paths but carry no secret material.
    pub fn default_seed() -> Self {
        Self {
            id: "default".into(),
            version: 1,
            connections: vec![ProviderConnection {
                id: "openai".into(),
                preset_id: Some("openai".into()),
                display_name: "OpenAI".into(),
                base_url: "https://api.openai.com/v1".into(),
                enabled: true,
            }],
            deployments: vec![ModelDeployment {
                id: "chat_default".into(),
                alias: "chat_default".into(),
                connection_id: "openai".into(),
                upstream_model: "gpt-4o-mini".into(),
                operation: OperationKind::Chat,
                enabled: true,
                endpoint: EndpointBinding {
                    adapter_id: AdapterId::new("openai_chat"),
                    endpoint_path: "/chat/completions".into(),
                    method: HttpMethod::Post,
                    stream_path: Some("/chat/completions".into()),
                },
                capabilities: OperationCapabilities {
                    tools: true,
                    json_schema: true,
                    streaming: true,
                    vision: false,
                    context_window: 128_000,
                    max_output_tokens: 8192,
                    embedding_dimensions: None,
                    rerank_max_docs: None,
                },
                billing: BillingScheme::Tokens {
                    input_per_million: 0.15,
                    output_per_million: 0.6,
                    cached_input_per_million: None,
                },
                default_params: ParameterOverrides::default(),
                // Production routes require Passed; ContractFirst is only for
                // explicit fixture routes with allow_contract_first.
                conformance: ConformanceState::Passed,
            }],
            routes: vec![
                RouteDefinition {
                    key: RouteKey::parse("platform.chat").expect("route"),
                    display_name: "Platform chat".into(),
                    operation: OperationKind::Chat,
                    targets: vec![RouteTarget {
                        deployment_id: "chat_default".into(),
                        enabled: true,
                        param_overrides: ParameterOverrides::default(),
                    }],
                    prompt_binding: None,
                    requirements: RouteRequirements::default(),
                    params: ParameterOverrides::default(),
                    admission: Some("openai_default".into()),
                    budget_policy_id: Some("tenant_default".into()),
                    version: 1,
                    tenant_id: None,
                },
                RouteDefinition {
                    key: RouteKey::parse("assistant.operator.chat").expect("route"),
                    display_name: "Assistant operator chat".into(),
                    operation: OperationKind::Chat,
                    targets: vec![RouteTarget {
                        deployment_id: "chat_default".into(),
                        enabled: true,
                        param_overrides: ParameterOverrides::default(),
                    }],
                    prompt_binding: None,
                    requirements: RouteRequirements::default(),
                    params: ParameterOverrides::default(),
                    admission: Some("openai_default".into()),
                    budget_policy_id: Some("tenant_default".into()),
                    version: 1,
                    tenant_id: None,
                },
            ],
            prompts: vec![SeedPrompt {
                key: "platform.chat".into(),
                display_name: "Platform chat".into(),
                active_version: None,
            }],
            rate_limit_policies: vec![SeedRateLimitPolicy {
                id: "openai_default".into(),
                policy: RateLimitPolicy {
                    requests_per_minute: Some(60),
                    tokens_per_minute: Some(100_000),
                    max_concurrency: Some(8),
                },
            }],
            budget_policies: vec![BudgetPolicyRecord {
                id: "tenant_default".into(),
                version: 1,
                name: "Platform default".into(),
                scope: Default::default(),
                budget_window: BudgetWindow::Month,
                limit_micros: 10_000_000,
                hard_stop: true,
                alert_thresholds_bps: vec![5_000, 8_000, 10_000],
                status: Default::default(),
                description: Some(
                    "Platform-wide monthly ceiling; override per tenant or route.".into(),
                ),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            }],
        }
    }

    pub fn contains_secret_material(&self) -> bool {
        let blob = serde_json::to_string(self).unwrap_or_default();
        blob.contains("sk-") || blob.contains("\"secret\"") || blob.contains("api_key")
    }

    pub fn to_candidate(&self) -> Result<ControlPlaneCandidate, AiError> {
        let mut candidate = ControlPlaneCandidate::default();
        for conn in &self.connections {
            candidate.connections.insert(conn.id.clone(), conn.clone());
        }
        for dep in &self.deployments {
            candidate.deployments.insert(dep.id.clone(), dep.clone());
        }
        for route in &self.routes {
            if let Some(tenant) = &route.tenant_id {
                candidate
                    .routes
                    .insert_tenant(tenant.clone(), route.clone());
            } else {
                candidate.routes.insert_global(route.clone());
            }
        }
        for prompt in &self.prompts {
            candidate.prompts.by_key.insert(
                prompt.key.clone(),
                forge_model::PromptRecord {
                    key: prompt.key.clone(),
                    active_version: prompt.active_version.clone(),
                },
            );
        }
        for policy in &self.rate_limit_policies {
            candidate.admission_policies.by_id.insert(
                policy.id.clone(),
                forge_model::AdmissionPolicyRecord {
                    id: policy.id.clone(),
                    version: 1,
                    policy: policy.policy.clone(),
                },
            );
        }
        for policy in &self.budget_policies {
            candidate
                .budget_policies
                .by_id
                .insert(policy.id.clone(), policy.clone());
        }
        Ok(candidate)
    }
}

#[cfg(feature = "postgres")]
pub async fn apply_if_control_plane_empty(
    store: &ControlPlaneStore,
    live: &SnapshotStore,
    seed: &AiBootstrapSeed,
) -> Result<SeedReport, AiError> {
    if seed.contains_secret_material() {
        return Err(AiError::invalid_request(
            "bootstrap seed must not contain secret material",
        ));
    }
    if !store.is_control_plane_empty().await? {
        return Ok(SeedReport {
            applied: false,
            seed_id: seed.id.clone(),
            seed_version: seed.version,
            reason: "control plane not empty".into(),
        });
    }

    for conn in &seed.connections {
        store
            .upsert_connection(&crate::ConnectionScope::Deployment, conn, None)
            .await?;
    }
    for dep in &seed.deployments {
        store.upsert_deployment(dep, None).await?;
    }
    for policy in &seed.rate_limit_policies {
        store
            .upsert_rate_limit_policy(&policy.id, &policy.policy, None)
            .await?;
    }
    for policy in &seed.budget_policies {
        store.upsert_budget_policy(policy, None).await?;
    }
    for prompt in &seed.prompts {
        store
            .upsert_prompt_header(&prompt.key, &prompt.display_name, &[])
            .await?;
        store
            .insert_prompt_version(
                &prompt.key,
                prompt.active_version.as_deref().unwrap_or("v1"),
                "draft",
                serde_json::json!([]),
                "seed",
                "bootstrap",
            )
            .await?;
    }
    for route in &seed.routes {
        store.upsert_route(route, None).await?;
    }

    let candidate = store.load_candidate().await?;
    store.publish_candidate(live, candidate).await?;
    store.mark_seed_applied(&seed.id, seed.version).await?;

    Ok(SeedReport {
        applied: true,
        seed_id: seed.id.clone(),
        seed_version: seed.version,
        reason: "applied to empty control plane".into(),
    })
}
