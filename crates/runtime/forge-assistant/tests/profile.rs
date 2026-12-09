use forge_agent::ToolDefinition;
use forge_assistant::{load_profiles_from_value, load_skills_from_value};

#[test]
fn load_profiles_from_value_none_is_empty() {
    assert!(load_profiles_from_value(None).unwrap().is_empty());
}

#[test]
fn load_profiles_from_value_reads_operator() {
    let operator_value = toml::Value::Table(toml::toml! {
        [operator]
        instructions = "ops"
    });
    assert_eq!(
        load_profiles_from_value(Some(&operator_value)).unwrap()[0].id,
        "operator"
    );
}

#[test]
fn load_skills_from_value_rejects_unknown_tool() {
    let unknown_tool_value = toml::Value::Table(toml::toml! {
        [skills.refund]
        audiences = ["operator"]
        tools = ["missing.tool"]
    });
    assert!(load_skills_from_value(
        Some(&unknown_tool_value),
        &[ToolDefinition::new("docs.search", "docs.search")]
    )
    .is_err());
}
