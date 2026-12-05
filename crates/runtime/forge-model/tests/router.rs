//! Purpose routing / eligibility (Plan 3A Task 3).

use forge_compose::ProfileManifest;
use forge_model::{load_ai_config, resolve, Purpose, Requirements, RouteError};

fn profile(toml_src: &str) -> ProfileManifest {
    toml::from_str(toml_src).expect("profile")
}

const BASE: &str = r#"
name = "admin"
bundles = ["base"]

[ai]
default = "chat-model"

[ai.purposes]
tool_use = "tools-model"
chat = "chat-model"

[ai.fallback]
tool_use = ["chat-model"]

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "tools-model"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 128000
cost_per_1k_input = 0.1
cost_per_1k_output = 0.2

[[ai.models]]
id = "chat-model"
provider = "openai"
tools = false
json_schema = false
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.05
cost_per_1k_output = 0.1
"#;

#[test]
fn tool_use_never_selects_non_tool_model() {
    let cfg = load_ai_config(&profile(BASE)).expect("cfg");
    let id = resolve(
        &cfg,
        Purpose::ToolUse,
        Requirements {
            tools: true,
            ..Default::default()
        },
    )
    .expect("tools-model");
    assert_eq!(id.0, "tools-model");
}

#[test]
fn no_eligible_model_reports_missing_tools() {
    let toml = r#"
name = "admin"
bundles = ["base"]

[ai]
default = "chat-model"

[ai.purposes]
tool_use = "chat-model"

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "chat-model"
provider = "openai"
tools = false
json_schema = false
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0
"#;
    let cfg = load_ai_config(&profile(toml)).expect("cfg");
    match resolve(
        &cfg,
        Purpose::ToolUse,
        Requirements {
            tools: true,
            ..Default::default()
        },
    ) {
        Err(RouteError::NoEligibleModel { purpose, missing }) => {
            assert_eq!(purpose, Purpose::ToolUse);
            assert_eq!(missing, vec!["tools"]);
        }
        other => panic!("expected NoEligibleModel, got {other:?}"),
    }
}

#[test]
fn small_context_filtered_before_call() {
    let cfg = load_ai_config(&profile(BASE)).expect("cfg");
    match resolve(
        &cfg,
        Purpose::Chat,
        Requirements {
            min_context: 100_000,
            ..Default::default()
        },
    ) {
        Err(RouteError::NoEligibleModel { missing, .. }) => {
            assert!(missing.contains(&"context"));
        }
        other => panic!("expected context filter, got {other:?}"),
    }
}
