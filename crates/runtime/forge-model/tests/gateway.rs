//! External gateway passthrough (Plan 3A Task 6).

use forge_compose::ProfileManifest;
use forge_model::load_ai_config;

#[test]
fn gateway_url_overrides_provider_base() {
    let profile: ProfileManifest = toml::from_str(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "m1"
gateway_url = "https://gateway.example/v1"

[ai.purposes]
chat = "m1"

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "m1"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0
"#,
    )
    .unwrap();
    let cfg = load_ai_config(&profile).unwrap();
    let ep = cfg.provider_endpoint("openai").expect("endpoint");
    assert_eq!(ep.base_url, "https://gateway.example/v1");
    assert!(ep.via_gateway);
    assert!(ep.budget_advisory);
    assert_eq!(ep.budget_owner.as_deref(), Some("external_gateway"));
    assert_eq!(ep.api_key_env, "OPENAI_API_KEY");
}

#[test]
fn without_gateway_uses_provider_base() {
    let profile: ProfileManifest = toml::from_str(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "m1"

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "m1"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0
"#,
    )
    .unwrap();
    let cfg = load_ai_config(&profile).unwrap();
    let ep = cfg.provider_endpoint("openai").expect("endpoint");
    assert_eq!(ep.base_url, "https://api.openai.com/v1");
    assert!(!ep.via_gateway);
    assert!(!ep.budget_advisory);
    assert!(ep.budget_owner.is_none());
}
