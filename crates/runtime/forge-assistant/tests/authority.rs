//! Trusted tenant + resume authority (Task 7).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use forge_assistant::{
    assert_resume_authority, assert_tool_still_authorized, read_tenant_scope_from_identity,
    strip_forged_tenant_args, AssistantAuthority, AssistantRunMetadata, Audience,
    CapabilityToolSource, ResumeAuthorityError, TenantScope, ToolCall, ToolExecutionContext,
    ToolSource,
};
use forge_compose::{build_capability_catalog, CapabilityObservation};
use forge_contracts::agent::ToolCallKey;
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityError, CapabilityInvokeContext,
    CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_kernel::core::{ActorKind, Cancellation, Identity, ModuleId, TenantId};
use serde_json::{json, Value};

struct CapturingInvoker {
    last: Arc<Mutex<Option<CapabilityInvokeContext>>>,
}

impl CapabilityInvoker for CapturingInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: CapabilityInvokeContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        *self.last.lock().expect("poison") = Some(ctx);
        Box::pin(async move { Ok(input) })
    }
}

fn catalog(last: Arc<Mutex<Option<CapabilityInvokeContext>>>) -> forge_compose::CapabilityCatalog {
    let descriptor = CapabilityDescriptor::builder("orders.read")
        .version("1.0.0")
        .description("Read orders")
        .kind(CapabilityKind::Query)
        .input_schema(
            "orders.read.input",
            "1.0.0",
            json!({
                "type": "object",
                "properties": {
                    "limit": {"type": "integer"}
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
    let binding = CapabilityBinding::new(descriptor, Arc::new(CapturingInvoker { last }));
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

fn authority(tenant: TenantScope) -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: "user-1".into(),
        tenant,
        permission_version: 7,
        permissions: vec!["orders.read".into()],
        allowed_tools: vec!["orders.read".into()],
        profile_id: "operator".into(),
        audience: Audience::Operator,
    }
}

#[test]
fn identity_tenant_attr_becomes_trusted_scope() {
    let mut identity = Identity::default();
    identity
        .attrs
        .insert(forge_kernel::core::TENANT_ATTR, "acme");
    let scope =
        read_tenant_scope_from_identity(&identity, forge_assistant::TenantMode::Multi).unwrap();
    assert_eq!(scope, TenantScope::Tenant(TenantId::new("acme").unwrap()));
    assert_eq!(scope.scope_key(), "tenant:acme");
}

#[test]
fn forged_tenant_args_are_stripped() {
    let cleaned = strip_forged_tenant_args(json!({
        "limit": 3,
        "tenant_id": "evil",
        "tenant": "evil"
    }));
    assert_eq!(cleaned, json!({"limit": 3}));
}

#[tokio::test]
async fn capability_invoker_receives_trusted_tenant_not_model_arg() {
    let last = Arc::new(Mutex::new(None));
    let source = CapabilityToolSource::new(&catalog(Arc::clone(&last))).unwrap();
    let tenant = TenantScope::Tenant(TenantId::new("acme").unwrap());
    let mut identity = Identity::default();
    identity
        .attrs
        .insert("assistant.permissions", json!(["orders.read"]).to_string());
    let ctx = ToolExecutionContext {
        identity,
        tenant: tenant.clone(),
        actor: ActorKind::Agent,
        run_id: "run-9".into(),
        tool_call_key: ToolCallKey::new(1, "c1"),
        idempotency_key: "k".into(),
        trace_id: "t".into(),
        deadline_unix_ms: None,
        cancellation: Cancellation::new(),
        profile_id: "operator".into(),
        audience: Audience::Operator,
    };
    let out = source
        .invoke(
            ctx,
            ToolCall {
                name: "orders.read".into(),
                arguments: json!({"limit": 2, "tenant_id": "evil"}),
            },
        )
        .await
        .expect("invoke");
    assert_eq!(out.value, json!({"limit": 2}));
    let captured = last.lock().unwrap().clone().expect("ctx");
    assert_eq!(captured.tenant, tenant);
    assert_eq!(captured.run_id.as_deref(), Some("run-9"));
    assert_eq!(
        captured.tool_call_key.as_deref(),
        Some(ToolCallKey::new(1, "c1").as_str())
    );
}

#[test]
fn resume_authority_fails_closed_on_drift() {
    let stored =
        AssistantRunMetadata::from_authority(&authority(TenantScope::default_tenant()), "c1");
    let mut current = authority(TenantScope::default_tenant());
    current.actor_user_id = "other".into();
    let profile = forge_assistant::AssistantProfile {
        id: "operator".into(),
        audience: Audience::Operator,
        instructions: String::new(),
        locale: "en".into(),
        timezone: "UTC".into(),
        sources: vec![],
        skills: vec![],
        tools: vec!["orders.read".into()],
        escalation: forge_assistant::EscalationPolicy {
            max_turns: 10,
            handoff_queue: "ops".into(),
        },
    };
    assert!(matches!(
        assert_resume_authority(&stored, &current, &profile),
        Err(ResumeAuthorityError::ActorMismatch)
    ));

    let current = authority(TenantScope::Tenant(TenantId::new("other").unwrap()));
    assert!(matches!(
        assert_resume_authority(&stored, &current, &profile),
        Err(ResumeAuthorityError::TenantMismatch)
    ));

    let mut current = authority(TenantScope::default_tenant());
    current.permission_version = 99;
    assert!(matches!(
        assert_resume_authority(&stored, &current, &profile),
        Err(ResumeAuthorityError::PermissionVersionMismatch)
    ));

    let mut customer_profile = profile.clone();
    customer_profile.id = "customer".into();
    customer_profile.audience = Audience::Customer;
    let mut current = authority(TenantScope::default_tenant());
    current.profile_id = "customer".into();
    current.audience = Audience::Customer;
    assert!(matches!(
        assert_resume_authority(&stored, &current, &customer_profile),
        Err(ResumeAuthorityError::AudienceMismatch)
    ));
}

#[test]
fn tool_authorization_checks_allowlist_permission_and_version() {
    let auth = authority(TenantScope::default_tenant());
    let frozen = forge_agent::ToolOrigin::Capability {
        id: "orders.read".into(),
        version: "1.0.0".parse().unwrap(),
    };
    let live_ok = frozen.clone();
    assert_tool_still_authorized(&auth, "orders.read", "orders.read", &frozen, &live_ok).unwrap();

    assert!(matches!(
        assert_tool_still_authorized(&auth, "secret.tool", "secret.tool", &frozen, &live_ok),
        Err(ResumeAuthorityError::ToolNotAllowlisted(_))
    ));

    let live_drift = forge_agent::ToolOrigin::Capability {
        id: "orders.read".into(),
        version: "2.0.0".parse().unwrap(),
    };
    assert!(matches!(
        assert_tool_still_authorized(&auth, "orders.read", "orders.read", &frozen, &live_drift),
        Err(ResumeAuthorityError::CapabilityVersionDrift(_))
    ));

    let mut no_perm = auth.clone();
    no_perm.permissions.clear();
    assert!(matches!(
        assert_tool_still_authorized(&no_perm, "orders.read", "orders.read", &frozen, &live_ok),
        Err(ResumeAuthorityError::MissingPermission(_))
    ));
}

#[test]
fn run_metadata_round_trips_under_versioned_key() {
    let meta = AssistantRunMetadata::from_authority(
        &authority(TenantScope::Tenant(TenantId::new("acme").unwrap())),
        "conv-1",
    );
    let mut state = forge_agent::AgentRunState::new("r1", "conv-1", "hi", vec![]);
    meta.store_into(&mut state).unwrap();
    let loaded = AssistantRunMetadata::load_from(&state).unwrap();
    assert_eq!(loaded, meta);
    assert!(state
        .metadata
        .contains_key(forge_assistant::ASSISTANT_RUN_METADATA_KEY));
}
