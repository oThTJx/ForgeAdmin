//! Skills + external MCP ToolSource (Plan 3B Task 10).

use forge_agent::ToolDefinition;
use forge_assistant::{
    apply_skills, load_profiles_from_toml, load_skills, Audience, McpToolSource, ToolSource,
};
use forge_compose::ProfileManifest;
use forge_kernel::core::{ActorKind, Identity, ModuleContext};
use serde_json::json;

fn base_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition::new("payment.refund", "payment.refund"),
        ToolDefinition::new("orders.read", "orders.read"),
    ]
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
    let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"payment.refund"));
    assert!(names.contains(&"orders.read"));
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
    assert_eq!(tools[0].name, "orders.read");
}

#[tokio::test]
async fn external_mcp_tool_appears_without_engine_edits() {
    let src = McpToolSource::new("ext")
        .with_tool("lookup", "ext.lookup");
    src.set_response("lookup", json!({"hit": true}));
    let profile = load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
sources = ["mcp:ext"]
"#,
    )
    .unwrap()
    .remove(0);
    assert_eq!(profile.audience, Audience::Operator);
    let tools = src.tools(&profile);
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "ext.lookup");

    let out = src
        .invoke(
            ModuleContext {
                identity: Identity::default(),
                tenant: None,
                trace_id: "t".into(),
                actor: ActorKind::Agent,
            },
            forge_assistant::ToolCall {
                name: "ext.lookup".into(),
                arguments: json!({}),
            },
        )
        .await
        .unwrap();
    assert_eq!(out.value, json!({"hit": true}));
}
