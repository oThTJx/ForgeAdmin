use std::sync::{Arc, Mutex};

use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityInvokeContext,
    CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass,
    ModuleContextBridge, TenantScope,
};
use forge_kernel::core::{ActorKind, Identity, ModuleContext, ModuleId};
use serde_json::json;

struct RecordingService {
    calls: Mutex<Vec<String>>,
}

impl RecordingService {
    fn plan_for(&self, ctx: &ModuleContext, buyer_id: &str) -> String {
        let tag = format!(
            "{}:{}:{}",
            match &ctx.actor {
                ActorKind::User => "user",
                ActorKind::Job => "job",
                ActorKind::Agent => "agent",
                ActorKind::System { module } => module.as_str(),
            },
            ctx.trace_id,
            buyer_id
        );
        self.calls.lock().unwrap().push(tag.clone());
        tag
    }
}

struct PlanInvoker {
    service: Arc<RecordingService>,
}

impl CapabilityInvoker for PlanInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: serde_json::Value,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        serde_json::Value,
                        forge_contracts::capability::CapabilityError,
                    >,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let mctx = ModuleContext::from_invoke(ctx, ActorKind::User);
            let buyer = input.get("buyer_id").and_then(|v| v.as_str()).unwrap_or("");
            let out = self.service.plan_for(&mctx, buyer);
            Ok(json!({ "tag": out }))
        })
    }
}

fn descriptor() -> CapabilityDescriptor {
    CapabilityDescriptor::builder("demo.plan")
        .version("1.0.0")
        .description("Demo plan query")
        .kind(CapabilityKind::Query)
        .policy(CapabilityPolicy {
            policy: "demo.read".into(),
            permissions: vec!["demo.plan".into()],
            scopes: vec![],
            obligations: vec![],
        })
        .effect(EffectClass::ReadOnly)
        .idempotency(IdempotencyClass::NotApplicable)
        .audit(AuditClass::NotApplicable)
        .trace(true)
        .build()
        .expect("descriptor")
}

#[test]
fn from_invoke_carries_identity_and_trace() {
    let identity = Identity {
        user_id: Some("u42".into()),
        ..Identity::default()
    };
    let ctx = CapabilityInvokeContext {
        identity: identity.clone(),
        tenant: forge_contracts::capability::TenantScope::default_tenant(),
        trace_id: Some("trace-xyz".into()),
        idempotency_key: Some("key-1".into()),
        run_id: None,
        tool_call_key: None,
    };
    let mctx = ModuleContext::from_invoke(ctx, ActorKind::User);
    assert_eq!(mctx.identity.user_id.as_deref(), Some("u42"));
    assert_eq!(mctx.trace_id, "trace-xyz");
    assert!(matches!(mctx.actor, ActorKind::User));
}

#[tokio::test]
async fn typed_api_and_binding_reach_same_recorded_call() {
    let service = Arc::new(RecordingService {
        calls: Mutex::new(Vec::new()),
    });

    // Typed -api path
    let typed_ctx = ModuleContext {
        identity: Identity {
            user_id: Some("u1".into()),
            ..Identity::default()
        },
        tenant: None,
        trace_id: "same-trace".into(),
        actor: ActorKind::User,
    };
    let typed_tag = service.plan_for(&typed_ctx, "buyer-9");

    // Capability binding path (same service)
    let binding = CapabilityBinding::new(
        descriptor(),
        Arc::new(PlanInvoker {
            service: Arc::clone(&service),
        }),
    );
    let mut invoke_ctx = CapabilityInvokeContext::new(
        Identity {
            user_id: Some("u1".into()),
            ..Identity::default()
        },
        TenantScope::default_tenant(),
    );
    invoke_ctx.trace_id = Some("same-trace".into());
    let value = binding
        .invoker()
        .invoke(invoke_ctx, json!({ "buyer_id": "buyer-9" }))
        .await
        .expect("invoke");
    assert_eq!(value["tag"], typed_tag);

    let calls = service.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], calls[1]);
    assert!(calls[0].contains("same-trace"));
    assert!(calls[0].contains("buyer-9"));
    let _ = ModuleId::new("forge.module.demo");
}
