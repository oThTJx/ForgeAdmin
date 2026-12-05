//! Capability → Agent Tool projection (Plan 4A Task 2).

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_agent::{
    capability_tools, invoke_capability_tool, AgentPrincipal, ApprovalRequirement, CapabilityTool,
    ProjectionErrorCode,
};
use forge_compose::{build_capability_catalog, CapabilityObservation};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityError, CapabilityInvokeContext,
    CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_kernel::core::{Identity, ModuleId};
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

fn bind(
    id: &str,
    kind: CapabilityKind,
    effect: EffectClass,
    idem: IdempotencyClass,
    invoker: Arc<dyn CapabilityInvoker>,
) -> CapabilityBinding {
    let audit = if effect == EffectClass::ReadOnly {
        AuditClass::NotApplicable
    } else {
        AuditClass::Required
    };
    let desc = CapabilityDescriptor::builder(id)
        .version("1.0.0")
        .kind(kind)
        .policy(CapabilityPolicy {
            policy: format!("{id}.policy"),
            permissions: vec![format!("{id}.access")],
            scopes: vec![],
            obligations: vec![],
        })
        .effect(effect)
        .idempotency(idem)
        .audit(audit)
        .trace(true)
        .build()
        .expect("descriptor");
    CapabilityBinding::new(desc, invoker)
}

fn catalog_with(bindings: Vec<CapabilityBinding>) -> forge_compose::CapabilityCatalog {
    let module = ModuleId::new("forge.module.demo");
    let obs: Vec<_> = bindings
        .into_iter()
        .map(|binding| CapabilityObservation {
            module_id: module.clone(),
            binding,
        })
        .collect();
    build_capability_catalog(&[module], obs).expect("catalog")
}

#[test]
fn unknown_capability_tool_is_rejected() {
    let catalog = catalog_with(vec![]);
    assert!(capability_tools(&catalog).expect("empty").is_empty());
    let tool = CapabilityTool {
        capability_id: "missing.op".into(),
        version: semver::Version::new(1, 0, 0),
        definition: forge_agent::ToolDefinition::new("missing.op", "missing.op.access"),
        effect: EffectClass::ReadOnly,
        approval: ApprovalRequirement::None,
        idempotency: IdempotencyClass::NotApplicable,
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let err = rt
        .block_on(invoke_capability_tool(
            &catalog,
            &tool,
            CapabilityInvokeContext {
                identity: Identity::default(),
                trace_id: None,
                idempotency_key: None,
            },
            json!({}),
            &AgentPrincipal::new("u1", ["missing.op.access"]),
        ))
        .expect_err("missing");
    assert_eq!(err.code(), ProjectionErrorCode::CapabilityMissing);
    assert_eq!(err.as_code(), "PROJECTION_CAPABILITY_MISSING");
}

#[test]
fn event_kind_is_unsupported_as_tool() {
    let hits = Arc::new(AtomicUsize::new(0));
    let catalog = catalog_with(vec![bind(
        "demo.fired",
        CapabilityKind::Event,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
        }),
    )]);
    let err = capability_tools(&catalog).expect_err("event");
    assert_eq!(err.code(), ProjectionErrorCode::KindUnsupported);
    assert_eq!(err.as_code(), "PROJECTION_KIND_UNSUPPORTED");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn mutating_without_approval_rejected_before_handler() {
    let hits = Arc::new(AtomicUsize::new(0));
    let catalog = catalog_with(vec![bind(
        "demo.mutate",
        CapabilityKind::Command,
        EffectClass::Mutating,
        IdempotencyClass::Supported,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
        }),
    )]);
    // Force a tool that claims Mutating but Approval::None (bypass builder).
    let tools = capability_tools(&catalog).expect("tools");
    let mut tool = tools.into_iter().next().expect("one");
    tool.approval = ApprovalRequirement::None;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let err = rt
        .block_on(invoke_capability_tool(
            &catalog,
            &tool,
            CapabilityInvokeContext {
                identity: Identity::default(),
                trace_id: None,
                idempotency_key: None,
            },
            json!({}),
            &AgentPrincipal::new("u1", ["demo.mutate.access"]),
        ))
        .expect_err("approval");
    assert_eq!(err.code(), ProjectionErrorCode::ApprovalRequired);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn destructive_without_required_idempotency_rejected() {
    let hits = Arc::new(AtomicUsize::new(0));
    // Descriptor builder already requires Required for Destructive — craft via
    // Supported would fail build; use Mutating + force Destructive on tool surface.
    let catalog = catalog_with(vec![bind(
        "demo.destroy",
        CapabilityKind::Command,
        EffectClass::Destructive,
        IdempotencyClass::Required,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
        }),
    )]);
    let tools = capability_tools(&catalog).expect("tools");
    let mut tool = tools.into_iter().next().expect("one");
    tool.idempotency = IdempotencyClass::Supported;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let err = rt
        .block_on(invoke_capability_tool(
            &catalog,
            &tool,
            CapabilityInvokeContext {
                identity: Identity::default(),
                trace_id: None,
                idempotency_key: Some("k1".into()),
            },
            json!({}),
            &AgentPrincipal::new("u1", ["demo.destroy.access"]),
        ))
        .expect_err("idempotency");
    assert_eq!(err.code(), ProjectionErrorCode::IdempotencyRequired);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn denied_permission_never_invokes_handler() {
    let hits = Arc::new(AtomicUsize::new(0));
    let catalog = catalog_with(vec![bind(
        "demo.query",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
        }),
    )]);
    let tools = capability_tools(&catalog).expect("tools");
    let tool = tools.into_iter().next().expect("one");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let err = rt
        .block_on(invoke_capability_tool(
            &catalog,
            &tool,
            CapabilityInvokeContext {
                identity: Identity::default(),
                trace_id: None,
                idempotency_key: None,
            },
            json!({}),
            &AgentPrincipal::new("u1", ["other.access"]),
        ))
        .expect_err("denied");
    assert_eq!(err.code(), ProjectionErrorCode::PolicyUnknown);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn allowed_tool_invokes_catalog_binding_once() {
    let hits = Arc::new(AtomicUsize::new(0));
    let catalog = catalog_with(vec![bind(
        "demo.query",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
        }),
    )]);
    let tools = capability_tools(&catalog).expect("tools");
    let tool = tools.into_iter().next().expect("one");
    assert_eq!(tool.capability_id, "demo.query");
    assert_eq!(tool.definition.name, "demo.query");
    assert_eq!(tool.approval, ApprovalRequirement::None);

    let out = invoke_capability_tool(
        &catalog,
        &tool,
        CapabilityInvokeContext {
            identity: Identity::default(),
            trace_id: Some("t1".into()),
            idempotency_key: None,
        },
        json!({"n": 1}),
        &AgentPrincipal::new("u1", ["demo.query.access"]),
    )
    .await
    .expect("ok");
    assert_eq!(out, json!({"n": 1}));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
