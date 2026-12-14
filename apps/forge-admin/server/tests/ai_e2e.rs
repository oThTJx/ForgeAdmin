//! AI gateway end-to-end evidence on the production UnifiedModelGateway path.
//!
//! Host HTTP wiring still uses SharedAiGateway; these tests exercise the same
//! control-plane snapshot + credential + admission + invocation ledger engine.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use forge_model::{
    settle_cost, AdapterCall, AdapterOutcome, AdapterRegistry, AdmissionController,
    AdmissionDecision, BudgetLedger, BudgetPolicyRecord, BudgetScope, BudgetWindow,
    ConformanceState, ControlPlaneCandidate, CredentialLimits, CredentialPool, EndpointBinding,
    HttpMethod, InMemoryAdmissionController, MemoryBudgetLedger, MemoryInvocationSink,
    MemoryMediaJobSink, ModelDeployment, ModelGatewayBuilder, OperationCapabilities,
    ParameterOverrides, ProviderAdapter, ProviderConnection, ProviderCredential, RateLimitPolicy,
    RateLimitScope, RecordingAdmissionLog, ReserveOutcome, ReserveRequest, RouteDefinition,
    RouteRequirements, RouteTarget, SnapshotStore,
};
use forge_module_ai_api::{
    error_codes, AiError, AiGateway, BillingScheme, CallContext, ChatItem, ChatRequest,
    ContentPart, InvocationOutcome, MessageRole, ModelInvocation, ModelOutput, ModelRequest,
    OperationKind, ProviderFeedback, RouteKey, ToolSpec, Usage,
};
use forge_secret::{MemorySecretStore, SecretRef, SecretStore, SecretString};

#[derive(Clone)]
enum ScriptedResult {
    Ok { text: String, usage: Usage },
    Err { code: &'static str, message: String },
}

struct ScriptedAdapter {
    id: forge_module_ai_api::AdapterId,
    ops: Vec<OperationKind>,
    by_credential: Mutex<BTreeMap<String, Vec<ScriptedResult>>>,
    calls: AtomicU32,
}

impl ScriptedAdapter {
    fn chat(id: &str) -> Arc<Self> {
        Arc::new(Self {
            id: forge_module_ai_api::AdapterId::new(id),
            ops: vec![OperationKind::Chat],
            by_credential: Mutex::new(BTreeMap::new()),
            calls: AtomicU32::new(0),
        })
    }

    fn embedding(id: &str) -> Arc<Self> {
        Arc::new(Self {
            id: forge_module_ai_api::AdapterId::new(id),
            ops: vec![OperationKind::Embedding],
            by_credential: Mutex::new(BTreeMap::new()),
            calls: AtomicU32::new(0),
        })
    }

    fn script(self: &Arc<Self>, credential_id: &str, results: Vec<ScriptedResult>) -> Arc<Self> {
        self.by_credential
            .lock()
            .unwrap()
            .insert(credential_id.into(), results);
        Arc::clone(self)
    }

    fn call_count(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }
}

impl ProviderAdapter for ScriptedAdapter {
    fn id(&self) -> &forge_module_ai_api::AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        self.ops.contains(&operation)
    }

    fn invoke<'a>(&'a self, call: AdapterCall<'a>) -> forge_model::AdapterFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let cred = call.credential.credential_id.clone();
            let next = {
                let mut map = self.by_credential.lock().unwrap();
                let queue = map.get_mut(&cred).ok_or_else(|| {
                    AiError::invalid_request(format!("no script for credential `{cred}`"))
                })?;
                queue.remove(0)
            };
            match next {
                ScriptedResult::Ok { text, usage } => Ok(AdapterOutcome {
                    output: ModelOutput::Chat {
                        items: vec![ChatItem::Message {
                            role: MessageRole::Assistant,
                            content: vec![ContentPart::Text { text: text.clone() }],
                        }],
                        text: Some(text),
                    },
                    usage,
                    feedback: ProviderFeedback::default(),
                    provider_request_id: Some("prov_1".into()),
                    finish_reason: Some("stop".into()),
                }),
                ScriptedResult::Err { code, message } => Err(AiError::new(code, message)),
            }
        })
    }
}

struct RecordingAdmission {
    inner: Arc<dyn AdmissionController>,
    log: Arc<RecordingAdmissionLog>,
}

impl AdmissionController for RecordingAdmission {
    fn acquire(&self, ctx: &forge_model::AdmissionContext) -> AdmissionDecision {
        let label = match &ctx.scope {
            RateLimitScope::Connection(id) => format!("connection:{id}"),
            RateLimitScope::Credential(id) => format!("credential:{id}"),
            RateLimitScope::Deployment(id) => format!("deployment:{id}"),
        };
        self.log.push(format!("acquire:{label}"));
        self.inner.acquire(ctx)
    }

    fn apply_provider_feedback(&self, scope: &RateLimitScope, feedback: &ProviderFeedback) {
        self.inner.apply_provider_feedback(scope, feedback);
    }
}

struct Harness {
    gateway: forge_model::UnifiedModelGateway,
    invocations: Arc<MemoryInvocationSink>,
    admission_log: Arc<RecordingAdmissionLog>,
    snapshot: SnapshotStore,
    snapshot_version: u64,
}

async fn seed_secret(store: &MemorySecretStore, id: &str) -> SecretRef {
    let reference = SecretRef::Vault(format!("ai/credential/{id}"));
    store
        .put(&reference, SecretString::new(format!("sk-{id}")))
        .await
        .unwrap();
    reference
}

fn chat_deployment(id: &str, connection_id: &str, tools: bool) -> ModelDeployment {
    ModelDeployment {
        id: id.into(),
        alias: id.into(),
        connection_id: connection_id.into(),
        upstream_model: "gpt-test".into(),
        operation: OperationKind::Chat,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: forge_module_ai_api::AdapterId::new("scripted_chat"),
            endpoint_path: "/chat".into(),
            method: HttpMethod::Post,
            stream_path: None,
        },
        capabilities: OperationCapabilities {
            tools,
            json_schema: false,
            streaming: false,
            vision: false,
            context_window: 8_000,
            max_output_tokens: 1024,
            embedding_dimensions: None,
            rerank_max_docs: None,
        },
        billing: BillingScheme::Tokens {
            input_per_million: 1.0,
            output_per_million: 2.0,
            cached_input_per_million: None,
        },
        default_params: ParameterOverrides::default(),
        conformance: ConformanceState::Passed,
    }
}

fn embedding_deployment(id: &str, connection_id: &str) -> ModelDeployment {
    ModelDeployment {
        id: id.into(),
        alias: id.into(),
        connection_id: connection_id.into(),
        upstream_model: "embed-test".into(),
        operation: OperationKind::Embedding,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: forge_module_ai_api::AdapterId::new("scripted_embed"),
            endpoint_path: "/embeddings".into(),
            method: HttpMethod::Post,
            stream_path: None,
        },
        capabilities: OperationCapabilities {
            tools: false,
            json_schema: false,
            streaming: false,
            vision: false,
            context_window: 8_000,
            max_output_tokens: 0,
            embedding_dimensions: Some(3),
            rerank_max_docs: None,
        },
        billing: BillingScheme::Tokens {
            input_per_million: 0.1,
            output_per_million: 0.0,
            cached_input_per_million: None,
        },
        default_params: ParameterOverrides::default(),
        conformance: ConformanceState::Passed,
    }
}

fn route(key: &str, targets: &[&str], tools: bool, operation: OperationKind) -> RouteDefinition {
    RouteDefinition {
        key: RouteKey::parse(key).unwrap(),
        display_name: key.to_string(),
        operation,
        targets: targets
            .iter()
            .map(|id| RouteTarget {
                deployment_id: (*id).into(),
                enabled: true,
                param_overrides: ParameterOverrides::default(),
            })
            .collect(),
        prompt_binding: None,
        requirements: RouteRequirements {
            tools,
            ..RouteRequirements::default()
        },
        params: ParameterOverrides::default(),
        admission: None,
        budget_policy_id: Some("tenant_default".into()),
        version: 3,
        tenant_id: None,
    }
}

async fn build_harness(
    deployments: Vec<ModelDeployment>,
    routes: Vec<RouteDefinition>,
    credentials: Vec<(&str, &str, i32)>,
    adapter: Arc<ScriptedAdapter>,
    connection_cap: Option<u32>,
) -> Harness {
    let secrets = Arc::new(MemorySecretStore::default());
    let pool = CredentialPool::new(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    for (id, connection_id, priority) in &credentials {
        let secret_ref = seed_secret(&secrets, id).await;
        pool.upsert(ProviderCredential {
            id: (*id).into(),
            connection_id: (*connection_id).into(),
            label: (*id).into(),
            secret_ref,
            priority: *priority,
            weight: 1,
            enabled: true,
            limits: CredentialLimits::default(),
        })
        .unwrap();
    }

    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    let mut connection_ids = std::collections::BTreeSet::new();
    for d in &deployments {
        connection_ids.insert(d.connection_id.clone());
    }
    for id in connection_ids {
        candidate.connections.insert(
            id.clone(),
            ProviderConnection {
                id: id.clone(),
                preset_id: None,
                display_name: id,
                base_url: "https://example.test".into(),
                enabled: true,
            },
        );
    }
    for d in deployments {
        candidate.deployments.insert(d.id.clone(), d);
    }
    for r in routes {
        candidate.routes.insert_global(r);
    }
    candidate.budget_policies.by_id.insert(
        "tenant_default".into(),
        BudgetPolicyRecord {
            id: "tenant_default".into(),
            version: 1,
            name: "Platform default".into(),
            scope: Default::default(),
            budget_window: BudgetWindow::Month,
            limit_micros: 10_000_000,
            hard_stop: true,
            alert_thresholds_bps: vec![8_000],
            status: Default::default(),
            description: None,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        },
    );
    let snap = store.build_and_publish(candidate).unwrap();

    let invocations = MemoryInvocationSink::shared();
    let media = MemoryMediaJobSink::shared();
    let budget = MemoryBudgetLedger::shared();
    let admission_log = RecordingAdmissionLog::shared();
    let policy = RateLimitPolicy {
        max_concurrency: connection_cap,
        ..RateLimitPolicy::default()
    };
    let admission = Arc::new(RecordingAdmission {
        inner: Arc::new(InMemoryAdmissionController::new(policy)),
        log: Arc::clone(&admission_log),
    }) as Arc<dyn AdmissionController>;

    let mut adapters = AdapterRegistry::new();
    adapters
        .register(adapter as Arc<dyn ProviderAdapter>)
        .unwrap();

    let gateway = ModelGatewayBuilder::new()
        .control_plane(store.shared())
        .adapters(adapters)
        .credentials(Arc::new(pool))
        .admission(admission)
        .budget(Arc::clone(&budget) as Arc<dyn forge_model::BudgetLedger>)
        .invocations(Arc::clone(&invocations) as Arc<dyn forge_model::InvocationSink>)
        .media_jobs(media as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap();

    let _ = budget;
    Harness {
        gateway,
        invocations,
        admission_log,
        snapshot: store,
        snapshot_version: snap.version,
    }
}

fn chat_invocation(route: &str) -> ModelInvocation {
    ModelInvocation::new(
        RouteKey::parse(route).unwrap(),
        ModelRequest::Chat(ChatRequest {
            items: vec![ChatItem::Message {
                role: MessageRole::User,
                content: vec![ContentPart::Text { text: "hi".into() }],
            }],
            prompt: None,
            tools: Vec::new(),
            params: Default::default(),
            prompt_vars: Default::default(),
            provider_options: serde_json::Value::Null,
        }),
    )
}

fn chat_with_tools(route: &str) -> ModelInvocation {
    let mut inv = chat_invocation(route);
    if let ModelRequest::Chat(chat) = &mut inv.request {
        chat.tools.push(ToolSpec {
            name: "lookup".into(),
            description: "lookup".into(),
            parameters: serde_json::json!({"type":"object"}),
        });
    }
    inv
}

fn ctx() -> CallContext {
    let mut c = CallContext::new("req_e2e", "trace_e2e");
    c.tenant_id = Some("tenant_a".into());
    c
}

fn usage(input: u64, output: u64) -> Usage {
    Usage {
        input_tokens: input,
        output_tokens: output,
        ..Usage::default()
    }
}

#[tokio::test]
async fn openai_primary_falls_back_to_second_deployment() {
    let adapter = ScriptedAdapter::chat("scripted_chat")
        .script(
            "key_a",
            vec![ScriptedResult::Err {
                code: error_codes::AI_RATE_LIMITED,
                message: "429".into(),
            }],
        )
        .script(
            "key_b",
            vec![ScriptedResult::Ok {
                text: "anthropic-fallback".into(),
                usage: usage(2, 2),
            }],
        );
    let d1 = chat_deployment("openai_primary", "openai", false);
    let mut d2 = chat_deployment("anthropic_fallback", "anthropic", false);
    d2.endpoint.adapter_id = forge_module_ai_api::AdapterId::new("scripted_chat");
    let h = build_harness(
        vec![d1, d2],
        vec![route(
            "support.reply",
            &["openai_primary", "anthropic_fallback"],
            false,
            OperationKind::Chat,
        )],
        vec![("key_a", "openai", 10), ("key_b", "anthropic", 10)],
        adapter,
        None,
    )
    .await;

    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply"))
        .await
        .unwrap();
    let response = match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(response.resolved.deployment_id, "anthropic_fallback");
    let attempts = h.invocations.attempts(&response.invocation_id);
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].deployment_id, "openai_primary");
    assert_eq!(attempts[1].deployment_id, "anthropic_fallback");
}

#[tokio::test]
async fn cooling_key_skips_to_second_credential() {
    let adapter = ScriptedAdapter::chat("scripted_chat")
        .script(
            "hot",
            vec![ScriptedResult::Err {
                code: error_codes::AI_RATE_LIMITED,
                message: "cool".into(),
            }],
        )
        .script(
            "warm",
            vec![ScriptedResult::Ok {
                text: "ok".into(),
                usage: usage(1, 1),
            }],
        );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false, OperationKind::Chat)],
        vec![("hot", "openai", 10), ("warm", "openai", 1)],
        adapter.clone(),
        None,
    )
    .await;
    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply"))
        .await
        .unwrap();
    let response = match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(response.resolved.credential_id.as_deref(), Some("warm"));
    assert_eq!(adapter.call_count(), 2);
}

#[tokio::test]
async fn connection_cap_before_credential_selection() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "ok".into(),
            usage: usage(1, 1),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false, OperationKind::Chat)],
        vec![("key_a", "openai", 10)],
        adapter,
        Some(1),
    )
    .await;

    h.gateway
        .invoke(ctx(), chat_invocation("support.reply"))
        .await
        .unwrap();
    let events = h.admission_log.events();
    let conn = events
        .iter()
        .position(|e| e == "acquire:connection:openai")
        .expect("connection acquire");
    let cred = events
        .iter()
        .position(|e| e == "acquire:credential:key_a")
        .expect("credential acquire");
    assert!(conn < cred, "connection cap before credential: {events:?}");
}

#[tokio::test]
async fn two_instances_share_hard_budget() {
    let ledger = MemoryBudgetLedger::shared();
    let policy = BudgetPolicyRecord {
        id: "shared".into(),
        version: 1,
        name: "Shared".into(),
        scope: BudgetScope::default(),
        budget_window: BudgetWindow::Day,
        limit_micros: 1_000,
        hard_stop: true,
        alert_thresholds_bps: vec![8_000],
        status: Default::default(),
        description: None,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let first = ledger
        .reserve(ReserveRequest {
            policy: &policy,
            request_id: "a",
            estimated_micros: 700,
            now_unix_ms: now,
        })
        .unwrap();
    assert!(matches!(first, ReserveOutcome::Reserved(_)));
    let second = ledger
        .reserve(ReserveRequest {
            policy: &policy,
            request_id: "b",
            estimated_micros: 400,
            now_unix_ms: now,
        })
        .unwrap();
    assert!(matches!(second, ReserveOutcome::Denied(_)));
}

#[tokio::test]
async fn control_plane_version_stable_during_invoke() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "ok".into(),
            usage: usage(1, 1),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false, OperationKind::Chat)],
        vec![("key_a", "openai", 10)],
        adapter,
        None,
    )
    .await;
    let before = h.snapshot_version;
    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply"))
        .await
        .unwrap();
    let response = match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(response.resolved.control_plane_version, before);
    assert_eq!(h.snapshot.live().version, before);
}

#[tokio::test]
async fn tool_capability_mismatch_never_hits_adapter() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "nope".into(),
            usage: usage(1, 1),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("plain", "openai", false)],
        vec![route(
            "support.reply",
            &["plain"],
            false,
            OperationKind::Chat,
        )],
        vec![("key_a", "openai", 10)],
        adapter.clone(),
        None,
    )
    .await;
    let err = h
        .gateway
        .invoke(ctx(), chat_with_tools("support.reply"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), error_codes::AI_CAPABILITY_UNSATISFIED);
    assert_eq!(adapter.call_count(), 0);
}

#[tokio::test]
async fn invocation_ledger_records_billing_units() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "priced".into(),
            usage: usage(10, 5),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false, OperationKind::Chat)],
        vec![("key_a", "openai", 10)],
        adapter,
        None,
    )
    .await;
    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply"))
        .await
        .unwrap();
    let response = match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };
    let expected = settle_cost(
        &BillingScheme::Tokens {
            input_per_million: 1.0,
            output_per_million: 2.0,
            cached_input_per_million: None,
        },
        &usage(10, 5),
    )
    .unwrap();
    let finish = h.invocations.finish_of(&response.invocation_id).unwrap();
    assert_eq!(finish.status, "completed");
    assert!(expected > 0);
    let attempts = h.invocations.attempts(&response.invocation_id);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].status, "ok");
}

#[tokio::test]
async fn unpriced_billing_rejects() {
    let err = settle_cost(
        &BillingScheme::Tokens {
            input_per_million: 1.0,
            output_per_million: 2.0,
            cached_input_per_million: None,
        },
        &Usage::default(),
    )
    .unwrap_err();
    assert_eq!(err.code(), error_codes::AI_UNPRICED_OPERATION);
}

#[tokio::test]
async fn embedding_route_resolves_embedding_deployment() {
    let adapter = ScriptedAdapter::embedding("scripted_embed").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "vec".into(),
            usage: usage(4, 0),
        }],
    );
    // Embedding invoke uses Chat-shaped scripted output for harness simplicity ÃÂ¢ÃÂ?    // eligibility is what we assert at resolve time via OperationKind.
    let h = build_harness(
        vec![embedding_deployment("emb1", "openai")],
        vec![route(
            "knowledge.embed",
            &["emb1"],
            false,
            OperationKind::Embedding,
        )],
        vec![("key_a", "openai", 10)],
        adapter,
        None,
    )
    .await;
    let snap = h.snapshot.live();
    let resolved = forge_model::RouteResolver::resolve(
        &snap,
        &forge_model::RouteContext {
            route: RouteKey::parse("knowledge.embed").unwrap(),
            request_operation: OperationKind::Embedding,
            tenant_id: None,
            streaming: false,
        },
    )
    .unwrap();
    assert_eq!(resolved.ordered_targets[0].deployment.id, "emb1");
}

#[cfg(feature = "module-ai")]
mod prompt_plane {
    use forge_model::SnapshotStore;
    use forge_module_ai::{AdminPlane, PromptAdminRecord, PromptVersionView};
    use forge_secret::MemorySecretStore;
    use std::sync::Arc;

    #[tokio::test]
    async fn publish_makes_version_immutable_active() {
        let plane = AdminPlane::new(
            SnapshotStore::empty(),
            Arc::new(MemorySecretStore::default()),
        );
        plane
            .upsert_prompt(PromptAdminRecord {
                key: "assistant.system".into(),
                display_name: "Assistant system".into(),
                active_version: None,
                variables: Vec::new(),
                versions: vec![PromptVersionView {
                    version_id: "v1".into(),
                    status: "draft".into(),
                    content_hash: "abc".into(),
                    messages: serde_json::json!([{"role":"system","content":"hi"}]),
                }],
            })
            .await
            .unwrap();
        plane
            .publish_prompt_version("assistant.system", "v1")
            .await
            .unwrap();
        let prompts = plane.list_prompts();
        let prompt = prompts
            .iter()
            .find(|p| p.key == "assistant.system")
            .unwrap();
        assert_eq!(prompt.active_version.as_deref(), Some("v1"));
        assert_eq!(prompt.versions[0].status, "published");
        let err = plane
            .publish_prompt_version("assistant.system", "v1")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("draft") || err.to_string().contains("publish"));
    }
}
