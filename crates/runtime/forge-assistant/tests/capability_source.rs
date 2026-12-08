use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_assistant::{
    chat, load_profiles_from_toml, tool_call, AssistantRuntime, AssistantSession,
    CapabilityToolSource, ChatInput, ChatReply, MemoryConversationStore, ModelStep, ScriptedModel,
    SessionId, ToolCall, ToolSource,
};
use forge_compose::{build_capability_catalog, CapabilityObservation};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityError, CapabilityInvokeContext,
    CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_kernel::core::{ActorKind, Identity, ModuleContext, ModuleId};
use serde_json::{json, Value};

struct CountingInvoker {
    hits: Arc<AtomicUsize>,
}

impl CapabilityInvoker for CountingInvoker {
    fn invoke<'a>(
        &'a self,
        _ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        self.hits.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok(input) })
    }
}

fn catalog(hits: Arc<AtomicUsize>) -> forge_compose::CapabilityCatalog {
    let descriptor = CapabilityDescriptor::builder("orders.read")
        .version("1.0.0")
        .kind(CapabilityKind::Query)
        .policy(CapabilityPolicy {
            policy: "orders.read.policy".into(),
            permissions: vec!["orders.read".into()],
            scopes: vec![],
            obligations: vec![],
        })
        .effect(EffectClass::ReadOnly)
        .idempotency(IdempotencyClass::NotApplicable)
        .audit(AuditClass::NotApplicable)
        .trace(true)
        .build()
        .expect("descriptor");
    let binding = CapabilityBinding::new(descriptor, Arc::new(CountingInvoker { hits }));
    let module = ModuleId::new("forge.module.orders");
    build_capability_catalog(
        std::slice::from_ref(&module),
        [CapabilityObservation {
            module_id: module.clone(),
            binding,
        }],
    )
    .expect("catalog")
}

fn context(permissions: &[&str]) -> ModuleContext {
    let mut identity = Identity::default();
    identity
        .attrs
        .insert("assistant.permissions", json!(permissions).to_string());
    ModuleContext {
        identity,
        tenant: None,
        trace_id: "trace-1".into(),
        actor: ActorKind::Agent,
    }
}

#[tokio::test]
async fn capability_source_invokes_only_declared_permission() {
    let hits = Arc::new(AtomicUsize::new(0));
    let source = CapabilityToolSource::new(&catalog(Arc::clone(&hits))).expect("capability source");
    let out = source
        .invoke(
            context(&["orders.read"]),
            ToolCall {
                name: "orders.read".into(),
                arguments: json!({"limit": 3}),
            },
        )
        .await
        .expect("invoke");
    assert_eq!(out.value, json!({"limit": 3}));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let denied = source
        .invoke(
            context(&[]),
            ToolCall {
                name: "orders.read".into(),
                arguments: json!({}),
            },
        )
        .await;
    assert!(denied.is_err());
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn assistant_session_permissions_reach_capability_source() {
    let hits = Arc::new(AtomicUsize::new(0));
    let source = Arc::new(
        CapabilityToolSource::new(&catalog(Arc::clone(&hits))).expect("capability source"),
    );
    let model = Arc::new(ScriptedModel::new(vec![
        ModelStep::ToolCalls(vec![tool_call("orders.read", json!({"limit": 1}))]),
        ModelStep::Message("read complete".into()),
    ]));
    let runtime = AssistantRuntime::new(
        model,
        vec![source],
        Arc::new(MemoryConversationStore::new()),
    );
    let profile = load_profiles_from_toml(
        r#"
name = "assistant-test"
bundles = ["base"]
[assistant.operator]
instructions = "test"
sources = ["capabilities"]
tools = ["orders.read"]
"#,
    )
    .expect("profile")
    .remove(0);
    let session = AssistantSession {
        id: SessionId("u1:test".into()),
        principal: Identity::default(),
        permissions: vec!["orders.read".into()],
        profile,
    };
    let reply = chat(
        &runtime,
        &session,
        ChatInput {
            message: "read".into(),
            confirmation_token: None,
            pending_tool: None,
        },
    )
    .await
    .expect("chat");
    assert!(matches!(reply, ChatReply::Message(_)));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
