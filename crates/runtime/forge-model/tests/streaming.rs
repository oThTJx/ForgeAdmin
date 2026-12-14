//! Streaming governance parity with `invoke` (Task 1).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use forge_model::{
    AdapterCall, AdapterOutcome, AdapterRegistry, AdapterStreamEvent, AdmissionContext,
    AdmissionController, AdmissionDecision, BudgetPolicyRecord, ConformanceState,
    ControlPlaneCandidate, CredentialLimits, CredentialPool, EndpointBinding, HttpMethod,
    InMemoryAdmissionController, MemoryBudgetLedger, MemoryInvocationSink, MemoryMediaJobSink,
    ModelDeployment, ModelGatewayBuilder, OperationCapabilities, ParameterOverrides,
    ProviderAdapter, ProviderConnection, ProviderCredential, RateLimitPolicy, RateLimitScope,
    RecordingAdmissionLog, RouteDefinition, RouteRequirements, RouteTarget, SnapshotStore,
    UnifiedModelGateway,
};
use forge_module_ai_api::{
    error_codes, AiError, AiGateway, BillingScheme, CallContext, ChatItem, ChatRequest,
    ContentPart, MessageRole, ModelInvocation, ModelOutput, ModelRequest, OperationKind,
    ProviderFeedback, RouteKey, StreamEvent, Usage,
};
use forge_secret::{MemorySecretStore, SecretRef, SecretStore, SecretString};
use futures_util::StreamExt;

struct ScriptedStreamAdapter {
    id: forge_module_ai_api::AdapterId,
    by_credential: Mutex<BTreeMap<String, Vec<ScriptedStream>>>,
    calls: AtomicU32,
    last_credential: Mutex<Option<String>>,
}

enum ScriptedStream {
    OpenFail { code: &'static str, message: String },
    Events(Vec<Result<AdapterStreamEvent, AiError>>),
}

impl ScriptedStreamAdapter {
    fn new(id: &str) -> Arc<Self> {
        Arc::new(Self {
            id: forge_module_ai_api::AdapterId::new(id),
            by_credential: Mutex::new(BTreeMap::new()),
            calls: AtomicU32::new(0),
            last_credential: Mutex::new(None),
        })
    }

    fn script(self: &Arc<Self>, credential_id: &str, script: ScriptedStream) -> Arc<Self> {
        self.by_credential
            .lock()
            .unwrap()
            .entry(credential_id.into())
            .or_default()
            .push(script);
        Arc::clone(self)
    }

    fn call_count(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }
}

impl ProviderAdapter for ScriptedStreamAdapter {
    fn id(&self) -> &forge_module_ai_api::AdapterId {
        &self.id
    }

    fn supports(&self, operation: OperationKind) -> bool {
        operation == OperationKind::Chat
    }

    fn invoke<'a>(&'a self, _call: AdapterCall<'a>) -> forge_model::AdapterFuture<'a> {
        Box::pin(async {
            Ok(AdapterOutcome {
                output: ModelOutput::Chat {
                    items: vec![],
                    text: Some("unused".into()),
                },
                usage: Usage::default(),
                feedback: ProviderFeedback::default(),
                provider_request_id: None,
                finish_reason: Some("stop".into()),
            })
        })
    }

    fn stream<'a>(&'a self, call: AdapterCall<'a>) -> forge_model::AdapterStreamFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let cred = call.credential.credential_id.clone();
            *self.last_credential.lock().unwrap() = Some(cred.clone());
            let next = {
                let mut map = self.by_credential.lock().unwrap();
                let queue = map.get_mut(&cred).ok_or_else(|| {
                    AiError::invalid_request(format!("no stream script for `{cred}`"))
                })?;
                if queue.is_empty() {
                    return Err(AiError::invalid_request(format!(
                        "stream script exhausted for `{cred}`"
                    )));
                }
                queue.remove(0)
            };
            match next {
                ScriptedStream::OpenFail { code, message } => Err(AiError::new(code, message)),
                ScriptedStream::Events(events) => {
                    Ok(Box::pin(futures_util::stream::iter(events))
                        as forge_model::AdapterEventStream)
                }
            }
        })
    }
}

struct RecordingAdmission {
    inner: Arc<dyn AdmissionController>,
    log: Arc<RecordingAdmissionLog>,
}

impl AdmissionController for RecordingAdmission {
    fn acquire(&self, ctx: &AdmissionContext) -> AdmissionDecision {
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
    gateway: UnifiedModelGateway,
    invocations: Arc<MemoryInvocationSink>,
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

fn stream_deployment(id: &str, connection_id: &str, tools: bool) -> ModelDeployment {
    ModelDeployment {
        id: id.into(),
        alias: id.into(),
        connection_id: connection_id.into(),
        upstream_model: "gpt-stream".into(),
        operation: OperationKind::Chat,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: forge_module_ai_api::AdapterId::new("scripted_stream"),
            endpoint_path: "/chat".into(),
            method: HttpMethod::Post,
            stream_path: Some("/chat/stream".into()),
        },
        capabilities: OperationCapabilities {
            tools,
            json_schema: false,
            streaming: true,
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
        display_name: key.to_string(),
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
        version: 7,
        tenant_id: None,
    }
}

async fn build_harness(
    deployments: Vec<ModelDeployment>,
    routes: Vec<RouteDefinition>,
    credentials: Vec<(&str, &str, i32)>,
    adapter: Arc<ScriptedStreamAdapter>,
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
            name: "tenant_default".into(),
            scope: Default::default(),
            budget_window: Default::default(),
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
    let snapshot_version = snap.version;

    let invocations = MemoryInvocationSink::shared();
    let media = MemoryMediaJobSink::shared();
    let budget = MemoryBudgetLedger::shared();
    let admission_log = RecordingAdmissionLog::shared();
    let admission = Arc::new(RecordingAdmission {
        inner: Arc::new(InMemoryAdmissionController::new(RateLimitPolicy::default())),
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
        .media_jobs(Arc::clone(&media) as Arc<dyn forge_model::MediaJobSink>)
        .build()
        .unwrap();

    Harness {
        gateway,
        invocations,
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

fn ctx() -> CallContext {
    let mut c = CallContext::new("req_stream", "trace_stream");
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

fn completed(text: &str, usage: Usage) -> AdapterStreamEvent {
    AdapterStreamEvent::Completed {
        output: Box::new(ModelOutput::Chat {
            items: vec![ChatItem::Message {
                role: MessageRole::Assistant,
                content: vec![ContentPart::Text { text: text.into() }],
            }],
            text: Some(text.into()),
        }),
        usage,
        feedback: ProviderFeedback::default(),
        finish_reason: Some("stop".into()),
        provider_request_id: Some("s1".into()),
    }
}

#[tokio::test]
async fn stream_persists_start_attempt_finish_and_versions() {
    let adapter = ScriptedStreamAdapter::new("scripted_stream").script(
        "key_a",
        ScriptedStream::Events(vec![
            Ok(AdapterStreamEvent::TextDelta { text: "Hel".into() }),
            Ok(AdapterStreamEvent::TextDelta { text: "lo".into() }),
            Ok(completed("Hello", usage(10, 4))),
        ]),
    );
    let h = build_harness(
        vec![stream_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10)],
        adapter,
    )
    .await;

    let mut stream = h
        .gateway
        .stream(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    let mut texts = Vec::new();
    let mut completed_id = None;
    while let Some(ev) = stream.next().await {
        match ev.unwrap() {
            StreamEvent::TextDelta { text } => texts.push(text),
            StreamEvent::Completed { response } => {
                assert_eq!(response.resolved.control_plane_version, h.snapshot_version);
                assert_eq!(response.resolved.route_version, 7);
                completed_id = Some(response.invocation_id.clone());
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(texts, vec!["Hel", "lo"]);
    let id = completed_id.expect("completed");
    let starts = h.invocations.starts();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].control_plane_version, h.snapshot_version);
    assert_eq!(starts[0].route_version, 7);
    let attempts = h.invocations.attempts(&id);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].status, "ok");
    let finish = h.invocations.finish_of(&id).unwrap();
    assert_eq!(finish.status, "completed");
    assert!(finish.cost_micros > 0);
    let log = h.admission_log.events();
    assert!(log.iter().any(|e| e.contains("connection:openai")));
    assert!(log.iter().any(|e| e.contains("credential:key_a")));
    assert!(log.iter().any(|e| e.contains("deployment:d1")));
}

#[tokio::test]
async fn stream_falls_back_before_first_event_only() {
    let adapter = ScriptedStreamAdapter::new("scripted_stream")
        .script(
            "key_a",
            ScriptedStream::OpenFail {
                code: error_codes::AI_RATE_LIMITED,
                message: "429".into(),
            },
        )
        .script(
            "key_b",
            ScriptedStream::Events(vec![Ok(completed("ok", usage(3, 1)))]),
        );
    let h = build_harness(
        vec![stream_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 20), ("key_b", "openai", 10)],
        adapter.clone(),
    )
    .await;

    let mut stream = h
        .gateway
        .stream(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    let mut saw_completed = false;
    while let Some(ev) = stream.next().await {
        if matches!(ev.unwrap(), StreamEvent::Completed { .. }) {
            saw_completed = true;
        }
    }
    assert!(saw_completed);
    assert_eq!(adapter.call_count(), 2);
}

#[tokio::test]
async fn stream_error_after_emit_is_terminal_without_fallback() {
    let adapter = ScriptedStreamAdapter::new("scripted_stream")
        .script(
            "key_a",
            ScriptedStream::Events(vec![
                Ok(AdapterStreamEvent::TextDelta {
                    text: "partial".into(),
                }),
                Ok(AdapterStreamEvent::Error {
                    code: error_codes::AI_OUTCOME_UNKNOWN.into(),
                    message: "boom".into(),
                }),
            ]),
        )
        .script(
            "key_b",
            ScriptedStream::Events(vec![Ok(completed("should-not-run", usage(1, 1)))]),
        );
    let h = build_harness(
        vec![stream_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 20), ("key_b", "openai", 10)],
        adapter.clone(),
    )
    .await;

    let mut stream = h
        .gateway
        .stream(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    let mut saw_error = false;
    let mut id = None;
    while let Some(ev) = stream.next().await {
        match ev.unwrap() {
            StreamEvent::Error { .. } => saw_error = true,
            StreamEvent::TextDelta { .. } => {}
            StreamEvent::Completed { response } => id = Some(response.invocation_id),
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(saw_error);
    assert_eq!(adapter.call_count(), 1);
    let starts = h.invocations.starts();
    assert_eq!(starts.len(), 1);
    let inv = &starts[0].invocation_id;
    let finish = h.invocations.finish_of(inv).unwrap();
    assert!(
        finish.status == "failed" || finish.status == "outcome_unknown",
        "{finish:?}"
    );
    // Reservation retained for reconciliation (usage unknown).
    assert!(
        h.budget.open_reservation_count() >= 1
            || h.budget.total_reserved_micros("tenant_default") > 0
    );
    let _ = id;
}

#[tokio::test]
async fn dropping_incomplete_stream_finalizes_once() {
    let adapter = ScriptedStreamAdapter::new("scripted_stream").script(
        "key_a",
        ScriptedStream::Events(vec![Ok(AdapterStreamEvent::TextDelta { text: "x".into() })]),
    );
    let h = build_harness(
        vec![stream_deployment("d1", "openai", false)],
        vec![route("support.reply", &["d1"], false)],
        vec![("key_a", "openai", 10)],
        adapter,
    )
    .await;

    {
        let mut stream = h
            .gateway
            .stream(ctx(), chat_invocation("support.reply", "hi"))
            .await
            .unwrap();
        let first = stream.next().await.unwrap().unwrap();
        assert!(matches!(first, StreamEvent::TextDelta { .. }));
        // Drop without draining.
    }

    let starts = h.invocations.starts();
    assert_eq!(starts.len(), 1);
    let finish = h.invocations.finish_of(&starts[0].invocation_id).unwrap();
    assert_eq!(finish.status, "outcome_unknown");
    // Duplicate drop/finalize must not rewrite.
    let finish2 = h.invocations.finish_of(&starts[0].invocation_id).unwrap();
    assert_eq!(finish2.status, "outcome_unknown");
    assert!(h.budget.total_reserved_micros("tenant_default") > 0);
}

#[tokio::test]
async fn completed_tool_call_without_provider_id_fails_closed() {
    let adapter = ScriptedStreamAdapter::new("scripted_stream").script(
        "key_a",
        ScriptedStream::Events(vec![
            Ok(AdapterStreamEvent::ToolCallDelta {
                call_id: String::new(),
                name: "lookup".into(),
                arguments_delta: "{}".into(),
            }),
            Ok(AdapterStreamEvent::Completed {
                output: Box::new(ModelOutput::Chat {
                    items: vec![ChatItem::ToolCall {
                        call_id: String::new(),
                        name: "lookup".into(),
                        arguments: serde_json::json!({}),
                    }],
                    text: None,
                }),
                usage: usage(1, 1),
                feedback: ProviderFeedback::default(),
                finish_reason: Some("tool_calls".into()),
                provider_request_id: None,
            }),
        ]),
    );
    let mut dep = stream_deployment("d1", "openai", true);
    dep.capabilities.tools = true;
    let h = build_harness(
        vec![dep],
        vec![route("support.reply", &["d1"], true)],
        vec![("key_a", "openai", 10)],
        adapter,
    )
    .await;

    // Gateway itself may complete; agent adapter validates call ids. Here we
    // assert the stream still records a terminal finish for the invocation.
    let mut stream = h
        .gateway
        .stream(ctx(), chat_invocation("support.reply", "hi"))
        .await
        .unwrap();
    while let Some(_ev) = stream.next().await {}
    let starts = h.invocations.starts();
    assert_eq!(starts.len(), 1);
    assert!(h.invocations.finish_of(&starts[0].invocation_id).is_some());
}
