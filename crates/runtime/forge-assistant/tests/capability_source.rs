use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_assistant::{
    Audience, CapabilityToolSource, TenantScope, ToolCall, ToolExecutionContext, ToolSource,
};
use forge_compose::{build_capability_catalog, CapabilityObservation};
use forge_contracts::agent::ToolCallKey;
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityError, CapabilityInvokeContext,
    CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_kernel::core::{ActorKind, Cancellation, Identity, ModuleId};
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
        .description("Read order details")
        .kind(CapabilityKind::Query)
        .input_schema(
            "orders.read.input",
            "1.0.0",
            json!({
                "type": "object",
                "properties": {
                    "limit": { "type": "integer" }
                },
                "additionalProperties": false
            }),
        )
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
    let module = ModuleId::new("forge.module.sample");
    build_capability_catalog(
        std::slice::from_ref(&module),
        [CapabilityObservation {
            module_id: module.clone(),
            binding,
        }],
    )
    .expect("catalog")
}

fn context(permissions: &[&str]) -> ToolExecutionContext {
    let mut identity = Identity::default();
    identity
        .attrs
        .insert("assistant.permissions", json!(permissions).to_string());
    ToolExecutionContext {
        identity,
        tenant: TenantScope::default_tenant(),
        actor: ActorKind::Agent,
        run_id: "r1".into(),
        tool_call_key: ToolCallKey::new(0, "orders.read"),
        idempotency_key: "k1".into(),
        trace_id: "trace-1".into(),
        deadline_unix_ms: None,
        cancellation: Cancellation::new(),
        profile_id: "operator".into(),
        audience: Audience::Operator,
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
