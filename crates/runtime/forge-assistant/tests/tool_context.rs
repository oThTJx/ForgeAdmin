//! Trusted tool execution context must never be synthesized by production code.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_agent::{
    AgentApprovalPolicy, AgentPrincipal, IdempotencySupport, ToolOrigin, ToolSchema,
};
use forge_assistant::{
    AssistantAuthority, AssistantTool, AssistantToolCatalog, Audience, TenantScope, ToolCall,
    ToolExecutionContext, ToolResult, ToolSource, ToolSourceError,
};
use forge_contracts::agent::ToolCallKey;
use forge_contracts::capability::EffectClass;
use forge_kernel::core::Cancellation;
use serde_json::json;

struct RecordingSource {
    hits: Arc<AtomicUsize>,
}

impl RecordingSource {
    fn tool(&self) -> AssistantTool {
        let schema = ToolSchema::from_parts(
            "fixture.read",
            "fixture read",
            json!({"type":"object","properties":{},"additionalProperties":false}),
            None,
            ToolOrigin::BuiltIn {
                name: "fixture.read".into(),
            },
            AgentApprovalPolicy::None,
            "fixture.read",
            "ReadOnly",
            "LocalKey",
        );
        AssistantTool {
            schema,
            source_key: "fixture".into(),
            permission: "fixture.read".into(),
            effect: EffectClass::ReadOnly,
            idempotency: IdempotencySupport::LocalKey,
        }
    }
}

impl ToolSource for RecordingSource {
    fn source_key(&self) -> &'static str {
        "fixture"
    }

    fn project(
        &self,
        _profile: &forge_assistant::AssistantProfile,
        _authority: &AssistantAuthority,
    ) -> Result<Vec<AssistantTool>, ToolSourceError> {
        Ok(vec![self.tool()])
    }

    fn invoke<'a>(
        &'a self,
        _ctx: ToolExecutionContext,
        _call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>> {
        let hits = Arc::clone(&self.hits);
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(ToolResult {
                value: json!({"ok": true}),
            })
        })
    }
}

fn profile() -> forge_assistant::AssistantProfile {
    forge_assistant::AssistantProfile {
        id: "operator".into(),
        audience: Audience::Operator,
        instructions: String::new(),
        locale: "en".into(),
        timezone: "UTC".into(),
        sources: vec!["fixture".into()],
        skills: vec![],
        tools: vec!["fixture.read".into()],
        escalation: forge_assistant::EscalationPolicy {
            max_turns: 10,
            handoff_queue: "ops".into(),
        },
    }
}

fn authority() -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: "u1".into(),
        tenant: TenantScope::default_tenant(),
        permission_version: 1,
        permissions: vec!["fixture.read".into()],
        allowed_tools: vec!["fixture.read".into()],
        profile_id: "operator".into(),
        audience: Audience::Operator,
    }
}

fn registry(hits: Arc<AtomicUsize>) -> forge_agent::ToolRegistry {
    let source: Arc<dyn ToolSource> = Arc::new(RecordingSource { hits });
    AssistantToolCatalog::project(&profile(), &authority(), vec![source])
        .expect("catalog")
        .into_driving_registry()
}

fn principal() -> AgentPrincipal {
    let mut principal = AgentPrincipal::new("u1", ["fixture.read"]);
    principal.identity.attrs.insert("assistant.run_id", "run-1");
    principal
        .identity
        .attrs
        .insert("assistant.profile_id", "operator");
    principal
}

#[tokio::test]
async fn driving_registry_rejects_missing_audience() {
    let hits = Arc::new(AtomicUsize::new(0));
    let err = registry(Arc::clone(&hits))
        .invoke_keyed(
            &principal(),
            &Cancellation::new(),
            "fixture.read",
            json!({}),
            ToolCallKey::new(1, "call-1").as_str(),
            "idem-1",
        )
        .await
        .expect_err("missing audience must fail closed");
    assert!(err.to_string().contains("audience"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn driving_registry_rejects_missing_tool_call_key() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut principal = principal();
    principal
        .identity
        .attrs
        .insert("assistant.audience", "operator");
    let err = registry(Arc::clone(&hits))
        .invoke(&principal, &Cancellation::new(), "fixture.read", json!({}))
        .await
        .expect_err("missing tool call key must fail closed");
    assert!(err.to_string().contains("tool call key"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}
