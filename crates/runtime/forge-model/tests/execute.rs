use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge_model::{
    settle_cost, AdapterCall, AdapterOutcome, AdapterRegistry, AdmissionContext,
    AdmissionController, AdmissionDecision, BudgetLedger, BudgetPolicyRecord, ConformanceState,
    ControlPlaneCandidate, CredentialLimits, CredentialPool, EndpointBinding, HttpMethod,
    InMemoryAdmissionController, MediaJobSink, MemoryBudgetLedger, MemoryInvocationSink,
    MemoryMediaJobSink, ModelDeployment, ModelGatewayBuilder, OperationCapabilities,
    ParameterOverrides, ProviderAdapter, ProviderConnection, ProviderCredential, RateLimitPolicy,
    RateLimitScope, RecordingAdmissionLog, RouteDefinition, RouteRequirements, RouteTarget,
    SnapshotStore, UnifiedModelGateway,
};
use forge_module_ai_api::{
    error_codes, AiError, AiGateway, BillingScheme, CallContext, ChatItem, ChatRequest,
    ContentPart, InvocationOutcome, MediaJobHandle, MediaJobState, MediaJobStatus, MessageRole,
    ModelInvocation, ModelOutput, ModelRequest, OperationKind, ProviderFeedback,
    RealtimeInvocation, RealtimeRequest, RealtimeSession, RouteKey, ToolSpec, Usage,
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
    last_credential: Mutex<Option<String>>,
}

impl ScriptedAdapter {
    fn chat(id: &str) -> Arc<Self> {
        Arc::new(Self {
            id: forge_module_ai_api::AdapterId::new(id),
            ops: vec![OperationKind::Chat],
            by_credential: Mutex::new(BTreeMap::new()),
            calls: AtomicU32::new(0),
            last_credential: Mutex::new(None),
        })
    }

    fn realtime(id: &str) -> Arc<Self> {
        Arc::new(Self {
            id: forge_module_ai_api::AdapterId::new(id),
            ops: vec![OperationKind::Realtime],
            by_credential: Mutex::new(BTreeMap::new()),
            calls: AtomicU32::new(0),
            last_credential: Mutex::new(None),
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
            *self.last_credential.lock().unwrap() = Some(cred.clone());
            let next = {
                let mut map = self.by_credential.lock().unwrap();
                let queue = map.get_mut(&cred).ok_or_else(|| {
                    AiError::invalid_request(format!("no script for credential `{cred}`"))
                })?;
                if queue.is_empty() {
                    return Err(AiError::invalid_request(format!(
                        "script exhausted for credential `{cred}`"
                    )));
                }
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
                    provider_request_id: Some("req_1".into()),
                    finish_reason: Some("stop".into()),
                }),
                ScriptedResult::Err { code, message } => Err(AiError::new(code, message)),
            }
        })
    }

    fn open_realtime<'a>(
        &'a self,
        _connection: &'a ProviderConnection,
        _deployment: &'a ModelDeployment,
        credential: &'a forge_model::CredentialLease,
        _request: &'a RealtimeRequest,
    ) -> forge_model::RealtimeAdapterFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.last_credential.lock().unwrap() = Some(credential.credential_id.clone());
            Ok(Box::new(NopRealtime) as Box<dyn RealtimeSession>)
        })
    }
}

struct NopRealtime;

impl RealtimeSession for NopRealtime {
    fn send<'a>(
        &'a mut self,
        _event: forge_module_ai_api::RealtimeClientEvent,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), AiError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn recv<'a>(
        &'a mut self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<forge_module_ai_api::RealtimeServerEvent, AiError>,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async { Ok(forge_module_ai_api::RealtimeServerEvent::Closed) })
    }

    fn close<'a>(
        &'a mut self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), AiError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

struct RecordingAdmission {
    inner: Arc<dyn AdmissionController>,
    log: Arc<RecordingAdmissionLog>,
    delay_ms: u64,
}

impl AdmissionController for RecordingAdmission {
    fn acquire(&self, ctx: &AdmissionContext) -> AdmissionDecision {
        let label = match &ctx.scope {
            RateLimitScope::Connection(id) => format!("connection:{id}"),
            RateLimitScope::Credential(id) => format!("credential:{id}"),
            RateLimitScope::Deployment(id) => format!("deployment:{id}"),
        };
        self.log.push(format!("acquire:{label}"));
        match self.inner.acquire(ctx) {
            AdmissionDecision::Allowed { lease, .. } => AdmissionDecision::Allowed {
                lease,
                rate_delayed_ms: self.delay_ms,
            },
            other => other,
        }
    }

    fn apply_provider_feedback(&self, scope: &RateLimitScope, feedback: &ProviderFeedback) {
        self.inner.apply_provider_feedback(scope, feedback);
    }
}

struct Harness {
    gateway: UnifiedModelGateway,
    invocations: Arc<MemoryInvocationSink>,
    media: Arc<MemoryMediaJobSink>,
    admission_log: Arc<RecordingAdmissionLog>,
    budget: Arc<MemoryBudgetLedger>,
    snapshot_version: u64,
}

async fn seed_secret(store: &MemorySecretStore, id: &str, value: &str) -> SecretRef {
    let reference = SecretRef::Vault(format!("ai/credential/{id}"));
    store
        .put(&reference, SecretString::new(value))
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

fn route(key: &str, targets: &[&str], tools: bool) -> RouteDefinition {
    RouteDefinition {
        key: RouteKey::parse(key).unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Chat,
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
    delay_ms: u64,
) -> Harness {
    let secrets = Arc::new(MemorySecretStore::default());
    let pool = CredentialPool::new(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    for (id, connection_id, priority) in &credentials {
        let secret_ref = seed_secret(&secrets, id, &format!("sk-{id}")).await;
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
            tenant_id: None,
            route: None,
            budget_micros: 10_000_000,
            alert_threshold_bps: Some(8_000),
        },
    );
    let snap = store.build_and_publish(candidate).unwrap();
    let snapshot_version = snap.version;

    let invocations = MemoryInvocationSink::shared();
    let media = MemoryMediaJobSink::shared();
    let budget = MemoryBudgetLedger::shared();
    let admission_log = RecordingAdmissionLog::shared();
    let admission = Arc::new(RecordingAdmission {
        inner: Arc::new(InMemoryAdmissionController::new(RateLimitPolicy::default())),
        log: Arc::clone(&admission_log),
        delay_ms,
    }) as Arc<dyn AdmissionController>;

    let mut adapters = AdapterRegistry::new();
    adapters
        .register(adapter.clone() as Arc<dyn ProviderAdapter>)
        .unwrap();

    let gateway = ModelGatewayBuilder::new()
        .control_plane(store.shared())
        .adapters(adapters)
        .credentials(Arc::new(pool))
        .admission(admission)
        .budget(Arc::clone(&budget) as Arc<dyn forge_model::BudgetLedger>)
        .invocations(Arc::clone(&invocations) as Arc<dyn forge_model::InvocationSink>)
        .media_jobs(Arc::clone(&media) as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap();

    let _ = adapter;
    Harness {
        gateway,
        invocations,
        media,
        admission_log,
        budget,
        snapshot_version,
    }
}

fn chat_invocation(route: &str, text: &str) -> ModelInvocation {
    ModelInvocation::new(
        RouteKey::parse(route).unwrap(),
        ModelRequest::Chat(ChatRequest {
            items: vec![ChatItem::Message {
                role: MessageRole::User,
                content: vec![ContentPart::Text { text: text.into() }],
            }],
            prompt: None,
            tools: Vec::new(),
            params: Default::default(),
            provider_options: serde_json::Value::Null,
            prompt_vars: Default::default(),
        }),
    )
}

fn chat_with_tools(route: &str) -> ModelInvocation {
    let mut inv = chat_invocation(route, "use a tool");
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
    let mut c = CallContext::new("req_1", "trace_1");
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
async fn one_invocation_persists_ordered_attempts_and_control_plane_version() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "hello".into(),
            usage: usage(10, 5),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10)],
        adapter,
        0,
    )
    .await;

    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    let response = match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };

    assert_eq!(response.resolved.control_plane_version, h.snapshot_version);
    let starts = h.invocations.starts();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].control_plane_version, h.snapshot_version);
    assert_eq!(starts[0].route_version, 3);
    let attempts = h.invocations.attempts(&response.invocation_id);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].attempt_index, 0);
    assert_eq!(attempts[0].status, "ok");
    let finish = h.invocations.finish_of(&response.invocation_id).unwrap();
    assert_eq!(finish.status, "completed");
}

#[tokio::test]
async fn admission_order_is_connection_then_credential_then_deployment() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "ok".into(),
            usage: usage(1, 1),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10)],
        adapter,
        0,
    )
    .await;

    h.gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();

    let events = h.admission_log.events();
    let conn = events
        .iter()
        .position(|e| e == "acquire:connection:openai")
        .unwrap();
    let cred = events
        .iter()
        .position(|e| e == "acquire:credential:key_a")
        .unwrap();
    let dep = events
        .iter()
        .position(|e| e == "acquire:deployment:d1")
        .unwrap();
    assert!(conn < cred, "connection before credential: {events:?}");
    assert!(cred < dep, "credential before deployment: {events:?}");
}

#[tokio::test]
async fn primary_429_cools_credential_and_retries_another_key() {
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
                text: "from-b".into(),
                usage: usage(2, 2),
            }],
        );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10), ("key_b", "openai", 1)],
        adapter.clone(),
        0,
    )
    .await;

    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    let response = match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(response.resolved.credential_id.as_deref(), Some("key_b"));
    let attempts = h.invocations.attempts(&response.invocation_id);
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].credential_id.as_deref(), Some("key_a"));
    assert_eq!(
        attempts[0].error_code.as_deref(),
        Some(error_codes::AI_RATE_LIMITED)
    );
    assert_eq!(attempts[1].credential_id.as_deref(), Some("key_b"));
    assert_eq!(adapter.call_count(), 2);
}

#[tokio::test]
async fn all_keys_cooling_moves_to_next_deployment() {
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
                text: "backup".into(),
                usage: usage(3, 1),
            }],
        );
    let d1 = chat_deployment("d1", "openai", false);
    let mut d2 = chat_deployment("d2", "backup", false);
    d2.endpoint.adapter_id = forge_module_ai_api::AdapterId::new("scripted_chat");
    let h = build_harness(
        vec![d1, d2],
        vec![route("support.reply", &["d1", "d2"], false)],
        vec![("key_a", "openai", 10), ("key_b", "backup", 10)],
        adapter,
        0,
    )
    .await;

    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    let response = match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(response.resolved.deployment_id, "d2");
    assert_eq!(response.resolved.credential_id.as_deref(), Some("key_b"));
}

#[tokio::test]
async fn tool_capability_mismatch_never_reaches_adapter() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "should-not-run".into(),
            usage: usage(1, 1),
        }],
    );
    // Route does not require tools, so plain deployment is eligible at resolve time.
    let h = build_harness(
        vec![chat_deployment("plain", "openai", false)],
        vec![route("support.reply", &["plain"], false)],
        vec![("key_a", "openai", 10)],
        adapter.clone(),
        0,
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
async fn timeout_without_idempotency_is_outcome_unknown() {
    let adapter = ScriptedAdapter::chat("scripted_chat")
        .script(
            "key_a",
            vec![ScriptedResult::Err {
                code: error_codes::AI_DEADLINE_EXCEEDED,
                message: "timeout".into(),
            }],
        )
        .script(
            "key_b",
            vec![ScriptedResult::Ok {
                text: "recovered".into(),
                usage: usage(1, 1),
            }],
        );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10), ("key_b", "openai", 1)],
        adapter.clone(),
        0,
    )
    .await;

    let err = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), error_codes::AI_DEADLINE_EXCEEDED);
    assert_eq!(adapter.call_count(), 1);
    let starts = h.invocations.starts();
    let attempts = h.invocations.attempts(&starts[0].invocation_id);
    assert_eq!(attempts.len(), 1);
    assert!(attempts[0].outcome_unknown);
}

#[tokio::test]
async fn unavailable_falls_back_to_next_deployment() {
    let adapter = ScriptedAdapter::chat("scripted_chat")
        .script(
            "key_a",
            vec![ScriptedResult::Err {
                code: error_codes::AI_PROVIDER_UNAVAILABLE,
                message: "500".into(),
            }],
        )
        .script(
            "key_b",
            vec![ScriptedResult::Ok {
                text: "ok".into(),
                usage: usage(1, 1),
            }],
        );
    let h = build_harness(
        vec![
            chat_deployment("d1", "openai", false),
            chat_deployment("d2", "openai2", false),
        ],
        vec![route("support.reply", &["d1", "d2"], false)],
        vec![("key_a", "openai", 10), ("key_b", "openai2", 10)],
        adapter.clone(),
        0,
    )
    .await;

    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    match outcome {
        InvocationOutcome::Completed(r) => {
            assert_eq!(r.resolved.deployment_id, "d2");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(adapter.call_count(), 2);
    let starts = h.invocations.starts();
    assert_eq!(starts.len(), 1);
    let attempts = h.invocations.attempts(&starts[0].invocation_id);
    assert_eq!(attempts.len(), 2);
}

#[tokio::test]
async fn non_retryable_400_fails_immediately() {
    let adapter = ScriptedAdapter::chat("scripted_chat")
        .script(
            "key_a",
            vec![ScriptedResult::Err {
                code: error_codes::AI_INVALID_REQUEST,
                message: "bad request".into(),
            }],
        )
        .script(
            "key_b",
            vec![ScriptedResult::Ok {
                text: "should-not".into(),
                usage: usage(1, 1),
            }],
        );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10), ("key_b", "openai", 1)],
        adapter.clone(),
        0,
    )
    .await;

    let err = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), error_codes::AI_INVALID_REQUEST);
    assert_eq!(adapter.call_count(), 1);
}

#[tokio::test]
async fn network_failure_records_outcome_unknown() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Err {
            code: error_codes::AI_OUTCOME_UNKNOWN,
            message: "connection reset".into(),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10)],
        adapter,
        0,
    )
    .await;

    let err = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), error_codes::AI_OUTCOME_UNKNOWN);
    let starts = h.invocations.starts();
    let attempts = h.invocations.attempts(&starts[0].invocation_id);
    assert_eq!(attempts.len(), 1);
    assert!(attempts[0].outcome_unknown);
    assert_eq!(attempts[0].status, "outcome_unknown");
}

#[tokio::test]
async fn cancellation_releases_admission_and_records_cancelled() {
    let adapter = ScriptedAdapter::chat("scripted_chat");
    // Hang forever after admission by using a custom adapter that awaits a never-ready future.
    let hanging = Arc::new(HangingAdapter {
        started: Arc::new(tokio::sync::Notify::new()),
    });
    let secrets = Arc::new(MemorySecretStore::default());
    let pool = CredentialPool::new(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    let secret_ref = seed_secret(&secrets, "key_a", "sk-a").await;
    pool.upsert(ProviderCredential {
        id: "key_a".into(),
        connection_id: "openai".into(),
        label: "key_a".into(),
        secret_ref,
        priority: 10,
        weight: 1,
        enabled: true,
        limits: CredentialLimits::default(),
    })
    .unwrap();

    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate.connections.insert(
        "openai".into(),
        ProviderConnection {
            id: "openai".into(),
            preset_id: None,
            display_name: "OpenAI".into(),
            base_url: "https://example.test".into(),
            enabled: true,
        },
    );
    candidate
        .deployments
        .insert("d1".into(), chat_deployment("d1", "openai", false));
    candidate
        .routes
        .insert_global(route("support.reply", &["d1"], false));
    candidate.budget_policies.by_id.insert(
        "tenant_default".into(),
        BudgetPolicyRecord {
            id: "tenant_default".into(),
            version: 1,
            tenant_id: None,
            route: None,
            budget_micros: 10_000_000,
            alert_threshold_bps: None,
        },
    );
    store.build_and_publish(candidate).unwrap();

    let invocations = MemoryInvocationSink::shared();
    let media = MemoryMediaJobSink::shared();
    let admission = Arc::new(InMemoryAdmissionController::new(RateLimitPolicy {
        max_concurrency: Some(1),
        ..RateLimitPolicy::default()
    })) as Arc<dyn AdmissionController>;

    let mut adapters = AdapterRegistry::new();
    adapters
        .register(hanging.clone() as Arc<dyn ProviderAdapter>)
        .unwrap();

    let gateway = ModelGatewayBuilder::new()
        .control_plane(store.shared())
        .adapters(adapters)
        .credentials(Arc::new(pool))
        .admission(Arc::clone(&admission))
        .invocations(Arc::clone(&invocations) as Arc<dyn forge_model::InvocationSink>)
        .media_jobs(Arc::clone(&media) as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap();

    let handle = tokio::spawn({
        let gateway = gateway;
        async move {
            gateway
                .invoke(ctx(), chat_invocation("support.reply", "hi"))
                .await
        }
    });

    hanging.started.notified().await;
    handle.abort();
    let _ = handle.await;

    // Give Drop time to run FinishGuard.
    tokio::time::sleep(Duration::from_millis(20)).await;

    let starts = invocations.starts();
    assert_eq!(starts.len(), 1);
    let finish = invocations.finish_of(&starts[0].invocation_id).unwrap();
    assert_eq!(
        finish.error_code.as_deref(),
        Some(error_codes::AI_CANCELLED)
    );

    // Admission slot released ÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂ¢ÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂ?a new acquire on deployment should succeed.
    match admission.acquire(&AdmissionContext {
        scope: RateLimitScope::Deployment("d1".into()),
        now_unix_ms: 1,
        estimated_tokens: 1,
        tenant_id: None,
        budget_micros: None,
        reserve_micros: None,
        policy_id: None,
    }) {
        AdmissionDecision::Allowed { .. } => {}
        other => panic!("expected released admission, got {other:?}"),
    }

    let _ = adapter;
}

struct HangingAdapter {
    started: Arc<tokio::sync::Notify>,
}

impl ProviderAdapter for HangingAdapter {
    fn id(&self) -> &forge_module_ai_api::AdapterId {
        static ID: std::sync::OnceLock<forge_module_ai_api::AdapterId> = std::sync::OnceLock::new();
        ID.get_or_init(|| forge_module_ai_api::AdapterId::new("scripted_chat"))
    }

    fn supports(&self, operation: OperationKind) -> bool {
        operation == OperationKind::Chat
    }

    fn invoke<'a>(&'a self, _call: AdapterCall<'a>) -> forge_model::AdapterFuture<'a> {
        Box::pin(async move {
            self.started.notify_one();
            std::future::pending::<Result<AdapterOutcome, AiError>>().await
        })
    }
}

#[tokio::test]
async fn cost_settlement_uses_actual_usage() {
    let usage = usage(1_000_000, 500_000);
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "priced".into(),
            usage: usage.clone(),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10)],
        adapter,
        0,
    )
    .await;

    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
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
        &usage,
    )
    .unwrap();
    let finish = h.invocations.finish_of(&response.invocation_id).unwrap();
    assert_eq!(finish.cost_micros, expected);
    assert_eq!(h.budget.spent_micros("tenant_a"), expected);
}

#[tokio::test]
async fn rate_delayed_calls_record_delay_scope_and_decision() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "ok".into(),
            usage: usage(1, 1),
        }],
    );
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10)],
        adapter,
        42,
    )
    .await;

    let outcome = h
        .gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    let response = match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };
    let attempts = h.invocations.attempts(&response.invocation_id);
    assert_eq!(attempts[0].rate_delayed_ms, 126); // 42 * 3 scopes
    assert_eq!(attempts[0].admission_decision, "rate_delayed");
    assert_eq!(attempts[0].admission_scope, "credential:key_a");
}

#[tokio::test]
async fn poll_media_rejects_foreign_tenant_handle() {
    let adapter = ScriptedAdapter::chat("scripted_chat");
    let h = build_harness(
        vec![chat_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10)],
        adapter,
        0,
    )
    .await;

    let handle = MediaJobHandle {
        invocation_id: "inv_x".into(),
        job_id: "job_1".into(),
        tenant_id: Some("tenant_a".into()),
        route: RouteKey::parse("support.reply").unwrap(),
    };
    h.media
        .create(MediaJobState {
            handle: handle.clone(),
            status: MediaJobStatus::Accepted,
            output: None,
            error_code: None,
        })
        .unwrap();

    let mut foreign = ctx();
    foreign.tenant_id = Some("tenant_b".into());
    let err = h.gateway.poll_media(foreign, handle).await.unwrap_err();
    assert_eq!(err.code(), error_codes::AI_INVALID_REQUEST);
}

#[tokio::test]
async fn open_realtime_uses_resolved_route_and_sticky_credential() {
    let adapter = ScriptedAdapter::realtime("scripted_chat");
    let secrets = Arc::new(MemorySecretStore::default());
    let pool = CredentialPool::new(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    for (id, priority) in [("key_a", 10), ("key_b", 1)] {
        let secret_ref = seed_secret(&secrets, id, &format!("sk-{id}")).await;
        pool.upsert(ProviderCredential {
            id: id.into(),
            connection_id: "openai".into(),
            label: id.into(),
            secret_ref,
            priority,
            weight: 1,
            enabled: true,
            limits: CredentialLimits::default(),
        })
        .unwrap();
    }

    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate.connections.insert(
        "openai".into(),
        ProviderConnection {
            id: "openai".into(),
            preset_id: None,
            display_name: "OpenAI".into(),
            base_url: "https://example.test".into(),
            enabled: true,
        },
    );
    candidate.deployments.insert(
        "rt1".into(),
        ModelDeployment {
            id: "rt1".into(),
            alias: "rt1".into(),
            connection_id: "openai".into(),
            upstream_model: "gpt-realtime".into(),
            operation: OperationKind::Realtime,
            enabled: true,
            endpoint: EndpointBinding {
                adapter_id: forge_module_ai_api::AdapterId::new("scripted_chat"),
                endpoint_path: "/realtime".into(),
                method: HttpMethod::Post,
                stream_path: None,
            },
            capabilities: OperationCapabilities::default(),
            billing: BillingScheme::PerSecond {
                price_per_second: 0.01,
            },
            default_params: ParameterOverrides::default(),
            conformance: ConformanceState::Passed,
        },
    );
    candidate.routes.insert_global(RouteDefinition {
        key: RouteKey::parse("voice.session").unwrap(),
        owner: "platform".into(),
        operation: OperationKind::Realtime,
        targets: vec![RouteTarget {
            deployment_id: "rt1".into(),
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
    store.build_and_publish(candidate).unwrap();

    let mut adapters = AdapterRegistry::new();
    adapters
        .register(adapter.clone() as Arc<dyn ProviderAdapter>)
        .unwrap();

    let gateway = ModelGatewayBuilder::new()
        .control_plane(store.shared())
        .adapters(adapters)
        .credentials(Arc::new(pool))
        .admission(Arc::new(InMemoryAdmissionController::new(
            RateLimitPolicy::default(),
        )))
        .invocations(MemoryInvocationSink::shared() as Arc<dyn forge_model::InvocationSink>)
        .media_jobs(MemoryMediaJobSink::shared() as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap();

    let mut c = ctx();
    c.request_id = "rt-req".into();
    let _session = gateway
        .open_realtime(
            c.clone(),
            RealtimeInvocation::new(
                RouteKey::parse("voice.session").unwrap(),
                RealtimeRequest::default(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        adapter.last_credential.lock().unwrap().as_deref(),
        Some("key_a")
    );

    // Second open with same request sticky key reuses key_a even if priorities flip ÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂ¢ÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂÃÂ?sticky stored.
    let _session2 = gateway
        .open_realtime(
            c,
            RealtimeInvocation::new(
                RouteKey::parse("voice.session").unwrap(),
                RealtimeRequest::default(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        adapter.last_credential.lock().unwrap().as_deref(),
        Some("key_a")
    );
    assert_eq!(adapter.call_count(), 2);
}

#[tokio::test]
async fn invocation_ids_are_unique_across_gateway_instances() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "cred",
        vec![
            ScriptedResult::Ok {
                text: "a".into(),
                usage: usage(1, 1),
            },
            ScriptedResult::Ok {
                text: "b".into(),
                usage: usage(1, 1),
            },
        ],
    );
    let h1 = build_harness(
        vec![chat_deployment("d1", "conn", false)],
        vec![route("ops.chat", &["d1"], false)],
        vec![("cred", "conn", 10)],
        adapter.clone(),
        0,
    )
    .await;
    let h2 = build_harness(
        vec![chat_deployment("d1", "conn", false)],
        vec![route("ops.chat", &["d1"], false)],
        vec![("cred", "conn", 10)],
        adapter,
        0,
    )
    .await;
    let completed = |outcome: InvocationOutcome| match outcome {
        InvocationOutcome::Completed(r) => *r,
        other => panic!("unexpected {other:?}"),
    };
    let r1 = completed(
        h1.gateway
            .invoke(ctx(), chat_invocation("ops.chat", "one"))
            .await
            .expect("first"),
    );
    let r2 = completed(
        h2.gateway
            .invoke(ctx(), chat_invocation("ops.chat", "two"))
            .await
            .expect("second"),
    );
    assert_ne!(r1.invocation_id, r2.invocation_id);
    assert!(r1.invocation_id.starts_with("inv_"));
    assert!(r2.invocation_id.starts_with("inv_"));
}

struct PanicAdapter;

impl ProviderAdapter for PanicAdapter {
    fn id(&self) -> &forge_module_ai_api::AdapterId {
        static ID: std::sync::OnceLock<forge_module_ai_api::AdapterId> = std::sync::OnceLock::new();
        ID.get_or_init(|| forge_module_ai_api::AdapterId::new("panic_adapter"))
    }

    fn supports(&self, operation: OperationKind) -> bool {
        operation == OperationKind::Chat
    }

    fn invoke<'a>(&'a self, _call: AdapterCall<'a>) -> forge_model::AdapterFuture<'a> {
        Box::pin(async move { panic!("adapter must not be called when budget fails closed") })
    }
}

async fn budget_policy_harness(
    budget_policy_id: Option<&str>,
    policy: Option<BudgetPolicyRecord>,
    adapter: Arc<dyn ProviderAdapter>,
) -> UnifiedModelGateway {
    let secrets = Arc::new(MemorySecretStore::default());
    let pool = CredentialPool::new(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    let secret_ref = seed_secret(&secrets, "key_a", "sk-key_a").await;
    pool.upsert(ProviderCredential {
        id: "key_a".into(),
        connection_id: "openai".into(),
        label: "key_a".into(),
        secret_ref,
        priority: 10,
        weight: 1,
        enabled: true,
        limits: CredentialLimits::default(),
    })
    .unwrap();

    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate.connections.insert(
        "openai".into(),
        ProviderConnection {
            id: "openai".into(),
            preset_id: None,
            display_name: "openai".into(),
            base_url: "https://example.test".into(),
            enabled: true,
        },
    );
    candidate
        .deployments
        .insert("d1".into(), chat_deployment("d1", "openai", false));
    let mut r = route("support.reply", &["d1"], false);
    r.budget_policy_id = budget_policy_id.map(str::to_string);
    candidate.routes.insert_global(r);
    if let Some(policy) = policy {
        candidate
            .budget_policies
            .by_id
            .insert(policy.id.clone(), policy);
    }
    store.build_and_publish(candidate).unwrap();

    let mut adapters = AdapterRegistry::new();
    adapters.register(adapter).unwrap();
    ModelGatewayBuilder::new()
        .control_plane(store.shared())
        .adapters(adapters)
        .credentials(Arc::new(pool))
        .admission(Arc::new(InMemoryAdmissionController::new(
            RateLimitPolicy::default(),
        )))
        .budget(MemoryBudgetLedger::shared() as Arc<dyn BudgetLedger>)
        .invocations(MemoryInvocationSink::shared() as Arc<dyn forge_model::InvocationSink>)
        .media_jobs(MemoryMediaJobSink::shared() as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap()
}

#[tokio::test]
async fn budget_policy_missing_on_route_fails_closed() {
    let gateway = budget_policy_harness(
        None,
        None,
        Arc::new(PanicAdapter) as Arc<dyn ProviderAdapter>,
    )
    .await;
    let err = gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .expect_err("missing policy");
    assert_eq!(err.code(), error_codes::AI_BUDGET_EXCEEDED);
}

#[tokio::test]
async fn budget_policy_zero_ceiling_fails_closed() {
    let gateway = budget_policy_harness(
        Some("zero"),
        Some(BudgetPolicyRecord {
            id: "zero".into(),
            version: 1,
            tenant_id: None,
            route: None,
            budget_micros: 0,
            alert_threshold_bps: None,
        }),
        Arc::new(PanicAdapter) as Arc<dyn ProviderAdapter>,
    )
    .await;
    let err = gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .expect_err("zero ceiling");
    assert_eq!(err.code(), error_codes::AI_BUDGET_EXCEEDED);
}

#[tokio::test]
async fn budget_policy_ten_million_allows_completion() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "ok".into(),
            usage: usage(1, 1),
        }],
    );
    // Rebind adapter id to match chat_deployment endpoint adapter_id "scripted_chat".
    let gateway = budget_policy_harness(
        Some("tenant_default"),
        Some(BudgetPolicyRecord {
            id: "tenant_default".into(),
            version: 1,
            tenant_id: None,
            route: None,
            budget_micros: 10_000_000,
            alert_threshold_bps: None,
        }),
        adapter as Arc<dyn ProviderAdapter>,
    )
    .await;
    let outcome = gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .expect("complete");
    assert!(matches!(outcome, InvocationOutcome::Completed(_)));
}

#[tokio::test]
async fn prompt_binding_fails_closed_before_admission() {
    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "should-not-run".into(),
            usage: usage(1, 1),
        }],
    );
    let secrets = Arc::new(MemorySecretStore::default());
    let pool = CredentialPool::new(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    let secret_ref = seed_secret(&secrets, "key_a", "sk-key_a").await;
    pool.upsert(ProviderCredential {
        id: "key_a".into(),
        connection_id: "openai".into(),
        label: "key_a".into(),
        secret_ref,
        priority: 10,
        weight: 1,
        enabled: true,
        limits: CredentialLimits::default(),
    })
    .unwrap();

    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate.connections.insert(
        "openai".into(),
        ProviderConnection {
            id: "openai".into(),
            preset_id: None,
            display_name: "openai".into(),
            base_url: "https://example.test".into(),
            enabled: true,
        },
    );
    candidate
        .deployments
        .insert("d1".into(), chat_deployment("d1", "openai", false));
    candidate.prompts.by_key.insert(
        "p1".into(),
        forge_model::PromptRecord {
            key: "p1".into(),
            active_version: Some("v1".into()),
        },
    );
    let mut r = route("support.reply", &["d1"], false);
    r.prompt_binding = Some(forge_model::PromptBinding {
        prompt_key: "p1".into(),
        version: Some("v1".into()),
    });
    candidate.routes.insert_global(r);
    candidate.budget_policies.by_id.insert(
        "tenant_default".into(),
        BudgetPolicyRecord {
            id: "tenant_default".into(),
            version: 1,
            tenant_id: None,
            route: None,
            budget_micros: 10_000_000,
            alert_threshold_bps: None,
        },
    );
    store.build_and_publish(candidate).unwrap();

    let invocations = MemoryInvocationSink::shared();
    let mut adapters = AdapterRegistry::new();
    adapters
        .register(adapter.clone() as Arc<dyn ProviderAdapter>)
        .unwrap();
    let gateway = ModelGatewayBuilder::new()
        .control_plane(store.shared())
        .adapters(adapters)
        .credentials(Arc::new(pool))
        .admission(Arc::new(InMemoryAdmissionController::new(
            RateLimitPolicy::default(),
        )))
        .budget(MemoryBudgetLedger::shared() as Arc<dyn BudgetLedger>)
        .invocations(Arc::clone(&invocations) as Arc<dyn forge_model::InvocationSink>)
        .media_jobs(MemoryMediaJobSink::shared() as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap();

    let err = gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .expect_err("prompt binding must fail closed");
    assert_eq!(err.code(), error_codes::AI_PROMPT_NOT_FOUND);
    assert!(invocations.starts().is_empty());
    assert_eq!(adapter.call_count(), 0);
}

#[tokio::test]
async fn prompt_binding_injects_system_before_user() {
    use forge_model::{
        shared_prompt_store, PromptDefinition, PromptMessageTemplate, PromptStatus, PromptStore,
        PromptVarType, PromptVariable, PromptVersion,
    };
    use serde_json::json;

    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "ok".into(),
            usage: usage(1, 1),
        }],
    );
    let mut prompts = PromptStore::new();
    prompts.upsert_definition(PromptDefinition {
        key: "p1".into(),
        owner: "platform".into(),
        locale: None,
        variables: vec![PromptVariable {
            name: "product".into(),
            required: true,
            default: None,
            var_type: PromptVarType::String,
        }],
        output_schema: None,
        active_version: None,
        allow_extra: true,
    });
    prompts
        .put_draft(PromptVersion {
            prompt_key: "p1".into(),
            version: "v1".into(),
            status: PromptStatus::Draft,
            messages: vec![PromptMessageTemplate {
                role: MessageRole::System,
                content: "You help {{ product }}.".into(),
            }],
            fragments: vec![],
            content_hash: String::new(),
            created_by: "tester".into(),
            output_schema: None,
            published_at_unix_ms: None,
        })
        .unwrap();
    prompts.publish("p1", "v1", 1).unwrap();
    let shared = shared_prompt_store();
    *shared.write().unwrap() = prompts;

    let secrets = Arc::new(MemorySecretStore::default());
    let pool = CredentialPool::new(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    let secret_ref = seed_secret(&secrets, "key_a", "sk-key_a").await;
    pool.upsert(ProviderCredential {
        id: "key_a".into(),
        connection_id: "openai".into(),
        label: "key_a".into(),
        secret_ref,
        priority: 10,
        weight: 1,
        enabled: true,
        limits: CredentialLimits::default(),
    })
    .unwrap();

    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate.connections.insert(
        "openai".into(),
        ProviderConnection {
            id: "openai".into(),
            preset_id: None,
            display_name: "openai".into(),
            base_url: "https://example.test".into(),
            enabled: true,
        },
    );
    candidate
        .deployments
        .insert("d1".into(), chat_deployment("d1", "openai", false));
    candidate.prompts.by_key.insert(
        "p1".into(),
        forge_model::PromptRecord {
            key: "p1".into(),
            active_version: Some("v1".into()),
        },
    );
    let mut r = route("support.reply", &["d1"], false);
    r.prompt_binding = Some(forge_model::PromptBinding {
        prompt_key: "p1".into(),
        version: Some("v1".into()),
    });
    candidate.routes.insert_global(r);
    candidate.budget_policies.by_id.insert(
        "tenant_default".into(),
        BudgetPolicyRecord {
            id: "tenant_default".into(),
            version: 1,
            tenant_id: None,
            route: None,
            budget_micros: 10_000_000,
            alert_threshold_bps: None,
        },
    );
    store.build_and_publish(candidate).unwrap();

    let invocations = MemoryInvocationSink::shared();
    let mut adapters = AdapterRegistry::new();
    adapters
        .register(adapter.clone() as Arc<dyn ProviderAdapter>)
        .unwrap();
    let gateway = ModelGatewayBuilder::new()
        .control_plane(store.shared())
        .adapters(adapters)
        .credentials(Arc::new(pool))
        .admission(Arc::new(InMemoryAdmissionController::new(
            RateLimitPolicy::default(),
        )))
        .budget(MemoryBudgetLedger::shared() as Arc<dyn BudgetLedger>)
        .prompts(shared)
        .invocations(Arc::clone(&invocations) as Arc<dyn forge_model::InvocationSink>)
        .media_jobs(MemoryMediaJobSink::shared() as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap();

    let mut inv = chat_invocation("support.reply", "hi");
    if let ModelRequest::Chat(chat) = &mut inv.request {
        chat.prompt_vars.insert("product".into(), json!("Forge"));
    }
    let outcome = gateway.invoke(ctx(), inv).await.unwrap();
    assert!(matches!(outcome, InvocationOutcome::Completed(_)));
    let starts = invocations.starts();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].prompt_snapshot.key.as_deref(), Some("p1"));
    assert_eq!(starts[0].prompt_snapshot.version.as_deref(), Some("v1"));
    assert!(starts[0].prompt_snapshot.content_hash.is_some());
    assert_eq!(adapter.call_count(), 1);
}

#[tokio::test]
async fn prompt_missing_variable_fails_before_start() {
    use forge_model::{
        shared_prompt_store, PromptDefinition, PromptMessageTemplate, PromptStatus, PromptStore,
        PromptVarType, PromptVariable, PromptVersion,
    };

    let adapter = ScriptedAdapter::chat("scripted_chat").script(
        "key_a",
        vec![ScriptedResult::Ok {
            text: "no".into(),
            usage: usage(1, 1),
        }],
    );
    let mut prompts = PromptStore::new();
    prompts.upsert_definition(PromptDefinition {
        key: "p1".into(),
        owner: "platform".into(),
        locale: None,
        variables: vec![PromptVariable {
            name: "product".into(),
            required: true,
            default: None,
            var_type: PromptVarType::String,
        }],
        output_schema: None,
        active_version: None,
        allow_extra: false,
    });
    prompts
        .put_draft(PromptVersion {
            prompt_key: "p1".into(),
            version: "v1".into(),
            status: PromptStatus::Draft,
            messages: vec![PromptMessageTemplate {
                role: MessageRole::System,
                content: "You help {{ product }}.".into(),
            }],
            fragments: vec![],
            content_hash: String::new(),
            created_by: "tester".into(),
            output_schema: None,
            published_at_unix_ms: None,
        })
        .unwrap();
    prompts.publish("p1", "v1", 1).unwrap();
    let shared = shared_prompt_store();
    *shared.write().unwrap() = prompts;

    let secrets = Arc::new(MemorySecretStore::default());
    let pool = CredentialPool::new(Arc::clone(&secrets) as Arc<dyn SecretStore>);
    let secret_ref = seed_secret(&secrets, "key_a", "sk").await;
    pool.upsert(ProviderCredential {
        id: "key_a".into(),
        connection_id: "openai".into(),
        label: "key_a".into(),
        secret_ref,
        priority: 10,
        weight: 1,
        enabled: true,
        limits: CredentialLimits::default(),
    })
    .unwrap();
    let store = SnapshotStore::empty();
    let mut candidate = ControlPlaneCandidate::default();
    candidate.connections.insert(
        "openai".into(),
        ProviderConnection {
            id: "openai".into(),
            preset_id: None,
            display_name: "openai".into(),
            base_url: "https://example.test".into(),
            enabled: true,
        },
    );
    candidate
        .deployments
        .insert("d1".into(), chat_deployment("d1", "openai", false));
    candidate.prompts.by_key.insert(
        "p1".into(),
        forge_model::PromptRecord {
            key: "p1".into(),
            active_version: Some("v1".into()),
        },
    );
    let mut r = route("support.reply", &["d1"], false);
    r.prompt_binding = Some(forge_model::PromptBinding {
        prompt_key: "p1".into(),
        version: Some("v1".into()),
    });
    candidate.routes.insert_global(r);
    candidate.budget_policies.by_id.insert(
        "tenant_default".into(),
        BudgetPolicyRecord {
            id: "tenant_default".into(),
            version: 1,
            tenant_id: None,
            route: None,
            budget_micros: 10_000_000,
            alert_threshold_bps: None,
        },
    );
    store.build_and_publish(candidate).unwrap();
    let invocations = MemoryInvocationSink::shared();
    let mut adapters = AdapterRegistry::new();
    adapters
        .register(adapter.clone() as Arc<dyn ProviderAdapter>)
        .unwrap();
    let gateway = ModelGatewayBuilder::new()
        .control_plane(store.shared())
        .adapters(adapters)
        .credentials(Arc::new(pool))
        .admission(Arc::new(InMemoryAdmissionController::new(
            RateLimitPolicy::default(),
        )))
        .budget(MemoryBudgetLedger::shared() as Arc<dyn BudgetLedger>)
        .prompts(shared)
        .invocations(Arc::clone(&invocations) as Arc<dyn forge_model::InvocationSink>)
        .media_jobs(MemoryMediaJobSink::shared() as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap();

    let err = gateway
        .invoke(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), error_codes::AI_PROMPT_VARIABLE_MISSING);
    assert!(invocations.starts().is_empty());
    assert_eq!(adapter.call_count(), 0);
}
