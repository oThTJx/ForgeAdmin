//! Capability → Agent Tool projection (strict schema + policy gates).

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_agent::{
    capability_tools, invoke_capability_tool, strip_forged_tenant_args, validate_capability_input,
    AgentApprovalPolicy, AgentPrincipal, ApprovalRequirement, CapabilityTool, CapabilityToolSet,
    IdempotencySupport, ProjectionErrorCode, ToolDefinition, ToolOrigin, ToolSchema,
};
use forge_compose::{build_capability_catalog, CapabilityObservation};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityError, CapabilityInvokeContext,
    CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_kernel::core::{Identity, ModuleId};
use serde_json::{json, Value};

fn tool_def(name: &str, permission: &str) -> ToolDefinition {
    let schema = ToolSchema::from_parts(
        name,
        format!("fixture tool {name}"),
        json!({"type": "object", "properties": {}, "additionalProperties": false}),
        None,
        ToolOrigin::BuiltIn { name: name.into() },
        AgentApprovalPolicy::None,
        permission,
        "ReadOnly",
        IdempotencySupport::Unsupported.as_str(),
    );
    ToolDefinition::from_schema(schema, permission, IdempotencySupport::Unsupported)
}

struct CountingInvoker {
    hits: Arc<AtomicUsize>,
    output: Option<Value>,
}

impl CapabilityInvoker for CountingInvoker {
    fn invoke<'a>(
        &'a self,
        _ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        self.hits.fetch_add(1, Ordering::SeqCst);
        let out = self.output.clone().unwrap_or(input);
        Box::pin(async move { Ok(out) })
    }
}

fn object_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "n": { "type": "integer" },
            "mode": { "type": "string", "enum": ["a", "b"] }
        },
        "required": ["n"],
        "additionalProperties": false
    })
}

fn output_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "n": { "type": "integer" }
        },
        "required": ["n"],
        "additionalProperties": false
    })
}

fn bind(
    id: &str,
    kind: CapabilityKind,
    effect: EffectClass,
    idem: IdempotencyClass,
    invoker: Arc<dyn CapabilityInvoker>,
) -> CapabilityBinding {
    bind_with_schemas(id, kind, effect, idem, Some(object_schema()), None, invoker)
}

fn bind_with_schemas(
    id: &str,
    kind: CapabilityKind,
    effect: EffectClass,
    idem: IdempotencyClass,
    input: Option<Value>,
    output: Option<Value>,
    invoker: Arc<dyn CapabilityInvoker>,
) -> CapabilityBinding {
    let audit = if effect == EffectClass::ReadOnly {
        AuditClass::NotApplicable
    } else {
        AuditClass::Required
    };
    let mut builder = CapabilityDescriptor::builder(id)
        .version("1.0.0")
        .description(format!("Capability {id}"))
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
        .trace(true);
    if let Some(doc) = input {
        builder = builder.input_schema(format!("{id}.input"), "1.0.0", doc);
    }
    if let Some(doc) = output {
        builder = builder.output_schema(format!("{id}.output"), "1.0.0", doc);
    }
    let desc = builder.build().expect("descriptor");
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
        definition: tool_def("missing.op", "missing.op.access"),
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
                tenant: forge_contracts::capability::TenantScope::default_tenant(),
                trace_id: None,
                idempotency_key: None,
                run_id: None,
                tool_call_key: None,
            },
            json!({"n": 1}),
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
            output: None,
        }),
    )]);
    let err = capability_tools(&catalog).expect_err("event");
    assert_eq!(err.code(), ProjectionErrorCode::KindUnsupported);
    assert_eq!(err.as_code(), "PROJECTION_KIND_UNSUPPORTED");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn missing_input_schema_rejected() {
    let catalog = catalog_with(vec![bind_with_schemas(
        "demo.bare",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        None,
        None,
        Arc::new(CountingInvoker {
            hits: Arc::new(AtomicUsize::new(0)),
            output: None,
        }),
    )]);
    let err = capability_tools(&catalog).expect_err("missing schema");
    assert_eq!(err.code(), ProjectionErrorCode::SchemaMissing);
    assert_eq!(err.as_code(), "PROJECTION_SCHEMA_MISSING");
}

#[test]
fn unsafe_additional_properties_rejected() {
    let catalog = catalog_with(vec![bind_with_schemas(
        "demo.loose",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Some(json!({"type": "object", "properties": {}, "additionalProperties": true})),
        None,
        Arc::new(CountingInvoker {
            hits: Arc::new(AtomicUsize::new(0)),
            output: None,
        }),
    )]);
    let err = capability_tools(&catalog).expect_err("unsafe");
    assert_eq!(err.code(), ProjectionErrorCode::SchemaUnsafe);
    assert_eq!(err.as_code(), "PROJECTION_SCHEMA_UNSAFE");
}

#[test]
fn typed_map_additional_properties_allowed() {
    let catalog = catalog_with(vec![bind_with_schemas(
        "demo.map",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Some(json!({
            "type": "object",
            "properties": {},
            "additionalProperties": { "type": "string" }
        })),
        None,
        Arc::new(CountingInvoker {
            hits: Arc::new(AtomicUsize::new(0)),
            output: None,
        }),
    )]);
    capability_tools(&catalog).expect("typed map ok");
}

#[test]
fn schema_checksum_drift_rejected() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut binding = bind(
        "demo.drift",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
            output: None,
        }),
    );
    // Corrupt checksum after build.
    let mut desc = binding.descriptor().clone();
    if let Some(input) = desc.input.as_mut() {
        input.checksum = "deadbeef".into();
    }
    // Rebuild binding with corrupted descriptor via JSON round-trip is hard;
    // assert enforce via CapabilityToolSet by constructing SchemaRef directly is covered
    // through validate on SchemaRef — here corrupt through unsafe transmute of catalog.
    // Instead: unit-test the projection path by re-binding with tampered checksum using
    // CapabilityBinding::new after manual descriptor mutation.
    use forge_contracts::capability::CapabilityBinding;
    binding = CapabilityBinding::new(
        desc,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
            output: None,
        }),
    );
    let catalog = catalog_with(vec![binding]);
    let err = capability_tools(&catalog).expect_err("drift");
    assert_eq!(err.code(), ProjectionErrorCode::SchemaDrift);
    assert_eq!(err.as_code(), "PROJECTION_SCHEMA_DRIFT");
}

#[test]
fn approval_requirement_maps_exactly_once() {
    assert_eq!(
        ApprovalRequirement::None.to_agent_policy(),
        forge_agent::AgentApprovalPolicy::None
    );
    assert_eq!(
        ApprovalRequirement::Confirm.to_agent_policy(),
        forge_agent::AgentApprovalPolicy::ConfirmByActor
    );
    assert_eq!(
        ApprovalRequirement::IndependentReview.to_agent_policy(),
        forge_agent::AgentApprovalPolicy::IndependentReview
    );

    let catalog = catalog_with(vec![
        bind(
            "demo.read",
            CapabilityKind::Query,
            EffectClass::ReadOnly,
            IdempotencyClass::NotApplicable,
            Arc::new(CountingInvoker {
                hits: Arc::new(AtomicUsize::new(0)),
                output: None,
            }),
        ),
        bind(
            "demo.write",
            CapabilityKind::Command,
            EffectClass::Mutating,
            IdempotencyClass::Supported,
            Arc::new(CountingInvoker {
                hits: Arc::new(AtomicUsize::new(0)),
                output: None,
            }),
        ),
        bind(
            "demo.destroy",
            CapabilityKind::Command,
            EffectClass::Destructive,
            IdempotencyClass::Required,
            Arc::new(CountingInvoker {
                hits: Arc::new(AtomicUsize::new(0)),
                output: None,
            }),
        ),
    ]);
    let tools = capability_tools(&catalog).expect("tools");
    let read = tools
        .iter()
        .find(|t| t.capability_id == "demo.read")
        .unwrap();
    let write = tools
        .iter()
        .find(|t| t.capability_id == "demo.write")
        .unwrap();
    let destroy = tools
        .iter()
        .find(|t| t.capability_id == "demo.destroy")
        .unwrap();
    assert_eq!(read.approval, ApprovalRequirement::None);
    assert_eq!(write.approval, ApprovalRequirement::Confirm);
    assert_eq!(destroy.approval, ApprovalRequirement::IndependentReview);
    assert_eq!(
        read.definition.schema.approval,
        forge_agent::AgentApprovalPolicy::None
    );
    assert_eq!(
        write.definition.schema.approval,
        forge_agent::AgentApprovalPolicy::ConfirmByActor
    );
    assert_eq!(
        destroy.definition.schema.approval,
        forge_agent::AgentApprovalPolicy::IndependentReview
    );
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
            output: None,
        }),
    )]);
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
                tenant: forge_contracts::capability::TenantScope::default_tenant(),
                trace_id: None,
                idempotency_key: None,
                run_id: None,
                tool_call_key: None,
            },
            json!({"n": 1}),
            &AgentPrincipal::new("u1", ["demo.mutate.access"]),
        ))
        .expect_err("approval");
    assert_eq!(err.code(), ProjectionErrorCode::ApprovalRequired);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn destructive_without_required_idempotency_rejected() {
    let hits = Arc::new(AtomicUsize::new(0));
    let catalog = catalog_with(vec![bind(
        "demo.destroy",
        CapabilityKind::Command,
        EffectClass::Destructive,
        IdempotencyClass::Required,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
            output: None,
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
                tenant: forge_contracts::capability::TenantScope::default_tenant(),
                trace_id: None,
                idempotency_key: Some("k1".into()),
                run_id: None,
                tool_call_key: None,
            },
            json!({"n": 1}),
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
            output: None,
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
                tenant: forge_contracts::capability::TenantScope::default_tenant(),
                trace_id: None,
                idempotency_key: None,
                run_id: None,
                tool_call_key: None,
            },
            json!({"n": 1}),
            &AgentPrincipal::new("u1", ["other.access"]),
        ))
        .expect_err("denied");
    assert_eq!(err.code(), ProjectionErrorCode::PolicyUnknown);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn invalid_inputs_never_hit_invoker() {
    let hits = Arc::new(AtomicUsize::new(0));
    let catalog = catalog_with(vec![bind(
        "demo.query",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
            output: None,
        }),
    )]);
    let set = CapabilityToolSet::from_catalog(&catalog, &["demo.query".into()]).expect("set");
    let tool = set.get("demo.query").expect("tool").clone();

    for bad in [
        json!({}),                      // missing required
        json!({"n": "x"}),              // wrong type
        json!({"n": 1, "mode": "z"}),   // invalid enum
        json!({"n": 1, "extra": true}), // extra property
    ] {
        let err = validate_capability_input(&tool, &bad).expect_err("bad input");
        assert_eq!(err.code(), ProjectionErrorCode::SchemaInvalid);
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn invalid_output_hits_once_and_rejects() {
    let hits = Arc::new(AtomicUsize::new(0));
    let catalog = catalog_with(vec![bind_with_schemas(
        "demo.query",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Some(object_schema()),
        Some(output_schema()),
        Arc::new(CountingInvoker {
            hits: Arc::clone(&hits),
            output: Some(json!({"n": "bad"})),
        }),
    )]);
    let tools = capability_tools(&catalog).expect("tools");
    let tool = tools.into_iter().next().expect("one");
    let err = invoke_capability_tool(
        &catalog,
        &tool,
        CapabilityInvokeContext {
            identity: Identity::default(),
            tenant: forge_contracts::capability::TenantScope::default_tenant(),
            trace_id: None,
            idempotency_key: None,
            run_id: None,
            tool_call_key: None,
        },
        json!({"n": 1}),
        &AgentPrincipal::new("u1", ["demo.query.access"]),
    )
    .await
    .expect_err("bad output");
    assert_eq!(err.code(), ProjectionErrorCode::OutputSchemaInvalid);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn invoke_strips_forged_tenant_and_keeps_trusted_ctx_tenant() {
    let last = Arc::new(std::sync::Mutex::new(None));
    struct Capture {
        last: Arc<std::sync::Mutex<Option<(CapabilityInvokeContext, Value)>>>,
    }
    impl CapabilityInvoker for Capture {
        fn invoke<'a>(
            &'a self,
            ctx: CapabilityInvokeContext,
            input: Value,
        ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
            *self.last.lock().expect("poison") = Some((ctx, input.clone()));
            Box::pin(async move { Ok(input) })
        }
    }
    let catalog = catalog_with(vec![bind(
        "demo.query",
        CapabilityKind::Query,
        EffectClass::ReadOnly,
        IdempotencyClass::NotApplicable,
        Arc::new(Capture {
            last: Arc::clone(&last),
        }),
    )]);
    let tools = capability_tools(&catalog).expect("tools");
    let tool = tools.into_iter().next().expect("one");
    let tenant = forge_contracts::capability::TenantScope::Tenant(
        forge_kernel::core::TenantId::new("acme").unwrap(),
    );
    let out = invoke_capability_tool(
        &catalog,
        &tool,
        CapabilityInvokeContext {
            identity: Identity::default(),
            tenant: tenant.clone(),
            trace_id: Some("t1".into()),
            idempotency_key: None,
            run_id: Some("run-1".into()),
            tool_call_key: None,
        },
        json!({"n": 1, "tenant_id": "evil", "tenant": "evil"}),
        &AgentPrincipal::new("u1", ["demo.query.access"]),
    )
    .await
    .expect("ok");
    assert_eq!(out, json!({"n": 1}));
    let (ctx, input) = last.lock().unwrap().clone().expect("captured");
    assert_eq!(ctx.tenant, tenant);
    assert_eq!(ctx.run_id.as_deref(), Some("run-1"));
    assert_eq!(input, json!({"n": 1}));
    assert_eq!(
        strip_forged_tenant_args(json!({"n": 1, "tenant": "x", "tenant_id": "y"})),
        json!({"n": 1})
    );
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
            output: None,
        }),
    )]);
    let tools = capability_tools(&catalog).expect("tools");
    let tool = tools.into_iter().next().expect("one");
    assert_eq!(tool.capability_id, "demo.query");
    assert_eq!(tool.definition.name(), "demo.query");
    assert_eq!(tool.approval, ApprovalRequirement::None);

    let out = invoke_capability_tool(
        &catalog,
        &tool,
        CapabilityInvokeContext {
            identity: Identity::default(),
            tenant: forge_contracts::capability::TenantScope::default_tenant(),
            trace_id: Some("t1".into()),
            idempotency_key: None,
            run_id: None,
            tool_call_key: None,
        },
        json!({"n": 1}),
        &AgentPrincipal::new("u1", ["demo.query.access"]),
    )
    .await
    .expect("ok");
    assert_eq!(out, json!({"n": 1}));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
