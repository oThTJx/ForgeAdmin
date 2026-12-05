//! External gateway_url passthrough (Plan 3A Task 6).

use forge_compose::ProfileManifest;
use forge_model::{load_ai_config, OpenAiCompatProvider, ProviderConfig};

fn profile(with_gateway: bool) -> ProfileManifest {
    let gw = if with_gateway {
        r#"gateway_url = "https://litellm.example/v1""#
    } else {
        ""
    };
    let toml = format!(
        r#"
name = "admin"
bundles = ["base"]
[ai]
default = "openai/gpt-4o-mini"
{gw}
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
"#
    );
    toml::from_str(&toml).expect("profile")
}

#[test]
fn gateway_url_overrides_provider_base_url() {
    let cfg = load_ai_config(&profile(true)).expect("cfg");
    assert!(cfg.uses_external_gateway());
    assert_eq!(
        cfg.effective_base_url("openai").expect("url"),
        "https://litellm.example/v1"
    );
    let provider = OpenAiCompatProvider::with_base_url(
        &cfg.effective_base_url("openai").unwrap(),
        "test-key",
    )
    .expect("provider");
    assert_eq!(provider.base_url(), "https://litellm.example/v1");
}

#[test]
fn without_gateway_uses_provider_base_url() {
    let cfg = load_ai_config(&profile(false)).expect("cfg");
    assert!(!cfg.uses_external_gateway());
    assert_eq!(
        cfg.effective_base_url("openai").expect("url"),
        "https://api.openai.com/v1"
    );
    let pcfg = ProviderConfig {
        base_url: "https://api.openai.com/v1".into(),
        api_key_env: "OPENAI_API_KEY".into(),
        gateway_url: None,
    };
    let provider = OpenAiCompatProvider::new(&pcfg, "test-key").expect("provider");
    assert_eq!(provider.base_url(), "https://api.openai.com/v1");
}
