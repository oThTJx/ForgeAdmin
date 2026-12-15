//! Skills + external MCP ToolSource (Plan 3B Task 10).

use forge_assistant::{
    apply_skills, load_profiles_from_toml, load_skills, AssistantAuthority, Audience,
    McpToolSource, TenantScope, ToolCall, ToolExecutionContext, ToolSource,
};
use forge_compose::ProfileManifest;
use forge_contracts::agent::ToolCallKey;
use forge_kernel::core::{ActorKind, Cancellation, Identity};
use serde_json::json;

fn base_tools() -> Vec<String> {
    vec!["payment.refund".into(), "orders.read".into()]
}

fn authority(profile: &forge_assistant::AssistantProfile) -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: "u1".into(),
        tenant: TenantScope::default_tenant(),
        permission_version: 0,
        permissions: vec![],
        allowed_tools: profile.tools.clone(),
        profile_id: profile.id.clone(),
        audience: profile.audience,
    }
}

fn exec_ctx(profile: &forge_assistant::AssistantProfile) -> ToolExecutionContext {
    ToolExecutionContext {
        identity: Identity::default(),
        tenant: TenantScope::default_tenant(),
        actor: ActorKind::Agent,
        run_id: "r1".into(),
        tool_call_key: ToolCallKey::new(0, "c1"),
        idempotency_key: "k1".into(),
        trace_id: "t".into(),
        deadline_unix_ms: None,
        cancellation: Cancellation::new(),
        profile_id: profile.id.clone(),
        audience: profile.audience,
    }
}

#[test]
fn enabling_refund_skill_adds_tools_and_guardrails() {
    let toml = r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "base ops"
sources = ["capabilities"]
skills = ["refund"]
tools = ["orders.read"]
[assistant.skills.refund]
audiences = ["operator"]
instructions = "Handle refunds carefully."
tools = ["payment.refund"]
guardrails = ["never refund without confirmation"]
"#;
    let profile = load_profiles_from_toml(toml).unwrap().remove(0);
    let manifest: ProfileManifest = toml::from_str(toml).unwrap();
    let skills = load_skills(&manifest, &base_tools()).unwrap();
    assert_eq!(skills.len(), 1);
    assert_eq!(skills[0].id, "refund");

    let (instructions, tools) = apply_skills(&profile, &skills, &base_tools());
    assert!(instructions.contains("Handle refunds carefully."));
    assert!(instructions.contains("never refund without confirmation"));
    assert!(tools.iter().any(|t| t == "payment.refund"));
    assert!(tools.iter().any(|t| t == "orders.read"));
}

#[test]
fn disabling_skill_reverts_tool_set() {
    let toml = r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "base ops"
skills = []
tools = ["orders.read"]
[assistant.skills.refund]
audiences = ["operator"]
tools = ["payment.refund"]
guardrails = ["x"]
"#;
    let profile = load_profiles_from_toml(toml).unwrap().remove(0);
    let manifest: ProfileManifest = toml::from_str(toml).unwrap();
    let skills = load_skills(&manifest, &base_tools()).unwrap();
    let (instructions, tools) = apply_skills(&profile, &skills, &base_tools());
    assert!(!instructions.contains("Guardrail"));
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0], "orders.read");
}

#[tokio::test]
async fn external_mcp_tool_appears_without_engine_edits() {
    let src = McpToolSource::new("ext").with_tool("lookup", "ext.lookup");
    src.set_response("lookup", json!({"hit": true}));
    let profile = load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
sources = ["mcp"]
tools = ["ext.lookup"]
"#,
    )
    .unwrap()
    .remove(0);
    assert_eq!(profile.audience, Audience::Operator);
    let tools = src.project(&profile, &authority(&profile)).unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name(), "ext.lookup");
    assert!(matches!(
        tools[0].schema.fingerprint.origin,
        forge_agent::ToolOrigin::ExternalMcp { .. }
    ));

    let out = src
        .invoke(
            exec_ctx(&profile),
            ToolCall {
                name: "ext.lookup".into(),
                arguments: json!({}),
            },
        )
        .await
        .unwrap();
    assert_eq!(out.value, json!({"hit": true}));
}

#[tokio::test]
async fn mcp_transport_errors_are_remote_uncertain_not_retryable() {
    let src = McpToolSource::new("ext").with_tool("lookup", "ext.lookup");
    src.set_fail_mode(Some(forge_assistant::McpFailMode::Timeout));
    let profile = load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
sources = ["mcp"]
tools = ["ext.lookup"]
"#,
    )
    .unwrap()
    .remove(0);
    let tools = src.project(&profile, &authority(&profile)).unwrap();
    assert_eq!(
        tools[0].idempotency,
        forge_agent::IdempotencySupport::Unknown
    );
    let err = src
        .invoke(
            exec_ctx(&profile),
            ToolCall {
                name: "ext.lookup".into(),
                arguments: json!({}),
            },
        )
        .await
        .expect_err("timeout");
    assert!(matches!(
        err,
        forge_assistant::ToolSourceError::RemoteUncertain(_)
    ));
}
