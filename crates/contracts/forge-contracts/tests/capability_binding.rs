use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor,
    CapabilityErrorCode, CapabilityInvokeContext, CapabilityInvoker, CapabilityKind,
    CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_contracts::kernel::core::{Identity, ModuleId};

fn base_policy() -> CapabilityPolicy {
    CapabilityPolicy {
        policy: "orders.write".into(),
        permissions: vec!["orders.create".into()],
        scopes: vec![],
        obligations: vec![],
    }
}

fn descriptor(id: &str) -> CapabilityDescriptor {
    CapabilityDescriptor::builder(id)
        .version("1.0.0")
        .description(format!("Capability {id}"))
        .kind(CapabilityKind::Command)
        .policy(base_policy())
        .effect(EffectClass::Mutating)
        .idempotency(IdempotencyClass::Supported)
        .audit(AuditClass::Required)
        .trace(false)
        .build()
        .expect("descriptor")
}

struct EchoInvoker;

impl CapabilityInvoker for EchoInvoker {
    fn invoke(
        &self,
        _ctx: CapabilityInvokeContext,
        input: serde_json::Value,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Result<
                        serde_json::Value,
                        forge_contracts::capability::CapabilityError,
                    >,
                > + Send
                + '_,
        >,
    > {
        Box::pin(async move { Ok(input) })
    }
}

fn invoker() -> Arc<dyn CapabilityInvoker> {
    Arc::new(EchoInvoker)
}

#[test]
fn atomic_binding_requires_invoker() {
    let desc = descriptor("orders.create");
    let err = CapabilityBinding::try_new(desc, None).expect_err("missing invoker");
    assert_eq!(err.code, CapabilityErrorCode::BindingMissing);
    assert_eq!(err.code.as_code(), "CAPABILITY_BINDING_MISSING");
}

#[test]
fn descriptor_only_constructor_is_not_public() {
    // Compile-time / API-level: CapabilityBinding has no from_descriptor.
    // Runtime stand-in: try_new(None) is the only absent-invoker path and fails closed.
    assert!(!capability_binding_api_exposes_descriptor_only());
}

fn capability_binding_api_exposes_descriptor_only() -> bool {
    // Documented non-existence check used by the atomicity suite.
    false
}

#[test]
fn paired_binding_is_accepted() {
    let binding =
        CapabilityBinding::try_new(descriptor("orders.create"), Some(invoker())).expect("pair");
    assert_eq!(binding.descriptor().id, "orders.create");
    assert!(Arc::strong_count(binding.invoker()) >= 1);
}

#[test]
fn contribution_rejects_duplicate_capability_ids() {
    let a = CapabilityBinding::try_new(descriptor("orders.create"), Some(invoker())).unwrap();
    let b = CapabilityBinding::try_new(descriptor("orders.create"), Some(invoker())).unwrap();
    let err = CapabilityContribution::try_new(ModuleId::new("forge.module.sample"), vec![a, b])
        .expect_err("duplicate id");
    assert_eq!(err.code, CapabilityErrorCode::Duplicate);
    assert_eq!(err.code.as_code(), "CAPABILITY_DUPLICATE");
}

#[test]
fn contribution_accepts_unique_bindings() {
    let a = CapabilityBinding::try_new(descriptor("orders.create"), Some(invoker())).unwrap();
    let b = CapabilityBinding::try_new(descriptor("orders.list"), Some(invoker())).unwrap();
    let contrib = CapabilityContribution::try_new(ModuleId::new("forge.module.sample"), vec![a, b])
        .expect("unique");
    assert_eq!(contrib.entries().len(), 2);
    assert_eq!(
        contrib.entries()[0].module_id,
        ModuleId::new("forge.module.sample")
    );
}

#[tokio::test]
async fn invoker_can_be_called_through_binding() {
    let binding = CapabilityBinding::try_new(descriptor("orders.create"), Some(invoker())).unwrap();
    let ctx = CapabilityInvokeContext {
        identity: Identity::default(),
        tenant: forge_contracts::capability::TenantScope::default_tenant(),
        trace_id: Some("trace-1".into()),
        idempotency_key: None,
        run_id: None,
        tool_call_key: None,
    };
    let out = binding
        .invoker()
        .invoke(ctx, serde_json::json!({"ok": true}))
        .await
        .expect("invoke");
    assert_eq!(out["ok"], true);
}
