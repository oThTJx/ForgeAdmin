//! [ai] profile config loader tests (Plan 3A Task 1).

use forge_compose::ProfileManifest;
use forge_model::{
    ai_config_from_document, ai_config_to_document, load_ai_config, ConfigError, Purpose,
};

fn profile_from(toml_src: &str) -> ProfileManifest {
    toml::from_str(toml_src).expect("profile toml")
}

#[test]
fn unknown_purpose_model_fails_closed() {
    let profile = profile_from(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "openai/gpt-4o-mini"

[ai.purposes]
chat = "openai/gpt-4o-mini"
tool_use = "no-such-model"

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "openai/gpt-4o-mini"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 128000
cost_per_1k_input = 0.15
cost_per_1k_output = 0.6
"#,
    );
    match load_ai_config(&profile) {
        Err(ConfigError::UnknownModel { purpose, model }) => {
            assert_eq!(purpose, "tool_use");
            assert_eq!(model, "no-such-model");
        }
        other => panic!("expected UnknownModel, got {other:?}"),
    }
}

#[test]
fn valid_profile_resolves_chat_to_default_when_purpose_omitted() {
    let profile = profile_from(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "openai/gpt-4o-mini"

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "openai/gpt-4o-mini"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 128000
cost_per_1k_input = 0.15
cost_per_1k_output = 0.6
"#,
    );
    let cfg = load_ai_config(&profile).expect("valid ai config");
    assert_eq!(cfg.default.0, "openai/gpt-4o-mini");
    assert_eq!(cfg.model_for(Purpose::Chat).0, "openai/gpt-4o-mini");
    assert!(cfg.registry.get("openai/gpt-4o-mini").is_some());
}

#[test]
fn missing_provider_for_model_is_invalid() {
    let profile = profile_from(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "orphan/model"

[[ai.models]]
id = "orphan/model"
provider = "missing-provider"
tools = false
json_schema = false
vision = false
streaming = false
context_window = 8
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0
"#,
    );
    match load_ai_config(&profile) {
        Err(ConfigError::Invalid(msg)) => {
            assert!(
                msg.contains("missing-provider") || msg.contains("orphan/model"),
                "msg={msg}"
            );
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn absent_ai_section_is_disabled() {
    let profile = profile_from(
        r#"
name = "admin"
bundles = ["base"]
"#,
    );
    let cfg = load_ai_config(&profile).expect("no ai is ok");
    assert!(!cfg.enabled());
}

#[test]
fn policy_document_round_trip() {
    let profile = profile_from(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "openai/gpt-4o-mini"
gateway_url = "https://gw.example/v1"

[ai.purposes]
tool_use = "openai/gpt-4o-mini"
chat = "openai/gpt-4o-mini"

[ai.fallback]
tool_use = ["openai/gpt-4o-mini"]

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[ai.limits]
max_cost_per_run_micros = 1000
max_tokens_per_call = 2048

[[ai.models]]
id = "openai/gpt-4o-mini"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 128000
cost_per_1k_input = 0.15
cost_per_1k_output = 0.6
"#,
    );
    let cfg = load_ai_config(&profile).expect("valid");
    let doc = ai_config_to_document(&cfg);
    let again = ai_config_from_document(doc).expect("round-trip");
    assert_eq!(again.default.0, "openai/gpt-4o-mini");
    assert_eq!(again.gateway_url.as_deref(), Some("https://gw.example/v1"));
    assert_eq!(again.model_for(Purpose::ToolUse).0, "openai/gpt-4o-mini");
    assert_eq!(again.limits.max_tokens_per_call, 2048);
    assert!(
        again
            .registry
            .get("openai/gpt-4o-mini")
            .unwrap()
            .capabilities
            .tools
    );
}
