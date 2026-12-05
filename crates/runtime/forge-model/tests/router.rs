//! Purpose routing eligibility (Plan 3A Task 3).

use forge_compose::ProfileManifest;
use forge_model::{load_ai_config, resolve, Purpose, Requirements, RouteError};

fn profile_from(toml_src: &str) -> ProfileManifest {
    toml::from_str(toml_src).expect("profile")
}

const ROUTING_PROFILE: &str = r#"
name = "admin"
bundles = ["base"]

[ai]
default = "openai/chat-only"

[ai.purposes]
tool_use = "openai/chat-only"
chat = "openai/chat-only"

[ai.fallback]
tool_use = ["openai/tool-model"]

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "openai/chat-only"
provider = "openai"
tools = false
json_schema = false
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.1
cost_per_1k_output = 0.2

[[ai.models]]
id = "openai/tool-model"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 32000
cost_per_1k_input = 0.2
cost_per_1k_output = 0.4
"#;

#[test]
fn tool_use_skips_non_tool_primary_and_picks_fallback() {
    let cfg = load_ai_config(&profile_from(ROUTING_PROFILE)).expect("cfg");
    let id = resolve(
        &cfg,
        Purpose::ToolUse,
        Requirements {
            tools: true,
            ..Requirements::default()
        },
    )
    .expect("route");
    assert_eq!(id.0, "openai/tool-model");
}

#[test]
fn context_requirement_fails_when_no_model_fits() {
    let cfg = load_ai_config(&profile_from(ROUTING_PROFILE)).expect("cfg");
    match resolve(
        &cfg,
        Purpose::Chat,
        Requirements {
            min_context: 1_000_000,
            ..Requirements::default()
        },
    ) {
        Err(RouteError::NoEligibleModel { purpose, missing }) => {
            assert_eq!(purpose, Purpose::Chat);
            assert!(missing.contains(&"context_window"));
        }
        other => panic!("expected NoEligibleModel, got {other:?}"),
    }
}

#[test]
fn tool_use_never_lands_on_non_tool_model() {
    let cfg = load_ai_config(&profile_from(ROUTING_PROFILE)).expect("cfg");
    // Remove fallback by resolving with a profile that only has chat-only for tool_use.
    let solo = r#"
name = "admin"
bundles = ["base"]
[ai]
default = "openai/chat-only"
[ai.purposes]
tool_use = "openai/chat-only"
[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"
[[ai.models]]
id = "openai/chat-only"
provider = "openai"
tools = false
json_schema = false
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.1
cost_per_1k_output = 0.2
"#;
    let cfg = load_ai_config(&profile_from(solo)).expect("cfg");
    let err = resolve(
        &cfg,
        Purpose::ToolUse,
        Requirements {
            tools: true,
            ..Requirements::default()
        },
    )
    .expect_err("must not select non-tool");
    match err {
        RouteError::NoEligibleModel { missing, .. } => assert!(missing.contains(&"tools")),
        other => panic!("unexpected {other:?}"),
    }
}
