//! Retry + fallback executor (Plan 3A Task 4).

use std::sync::{Arc, Mutex};

use forge_compose::ProfileManifest;
use forge_model::{
    load_ai_config, message, Completion, CompletionRequest, FallbackReason, GatewayError,
    MessageRole, ModelGateway, Provider, ProviderError, ProviderFuture, Purpose, ToolSpec, Usage,
};
use serde_json::json;

struct ScriptedProvider {
    always_rate_limit: bool,
    models: Mutex<Vec<String>>,
}

impl Provider for ScriptedProvider {
    fn complete<'a>(&'a self, req: CompletionRequest) -> ProviderFuture<'a> {
        self.models.lock().expect("poison").push(req.model.clone());
        let deny = self.always_rate_limit;
        Box::pin(async move {
            if deny {
                Err(ProviderError::RateLimited)
            } else {
                Ok(Completion {
                    content: "ok".into(),
                    tool_calls: vec![],
                    usage: Usage {
                        input_tokens: 1,
                        output_tokens: 1,
                    },
                })
            }
        })
    }
}

fn profile() -> ProfileManifest {
    toml::from_str(
        r#"
name = "admin"
bundles = ["base"]
[ai]
default = "openai/primary-tools"
[ai.purposes]
tool_use = "openai/primary-tools"
[ai.fallback]
tool_use = ["openai/secondary-tools", "openai/no-tools"]
[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"
[[ai.models]]
id = "openai/primary-tools"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 32000
cost_per_1k_input = 0.2
cost_per_1k_output = 0.4
[[ai.models]]
id = "openai/secondary-tools"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 16000
cost_per_1k_input = 0.1
cost_per_1k_output = 0.2
[[ai.models]]
id = "openai/no-tools"
provider = "openai"
tools = false
json_schema = false
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.05
cost_per_1k_output = 0.1
"#,
    )
    .expect("profile")
}

#[tokio::test]
async fn rate_limit_then_fallback_records_reason() {
    let cfg = load_ai_config(&profile()).expect("cfg");
    let provider = Arc::new(ScriptedProvider {
        always_rate_limit: false,
        models: Mutex::new(Vec::new()),
    });
    let gateway = ModelGateway::new(cfg)
        .expect("gw")
        .with_provider("openai", provider.clone());
    gateway.force_rate_limits(2);

    let out = gateway
        .complete(
            Purpose::ToolUse,
            CompletionRequest {
                model: String::new(),
                messages: vec![message(MessageRole::User, "x")],
                tools: vec![ToolSpec {
                    name: "demo.query".into(),
                    description: "q".into(),
                    parameters: json!({}),
                }],
                json_schema: None,
                max_tokens: None,
            },
        )
        .await
        .expect("complete");

    assert_eq!(out.model.0, "openai/secondary-tools");
    assert_eq!(out.fallback_reason, Some(FallbackReason::RateLimited));
    assert_eq!(out.fallback_reason.unwrap().as_str(), "rate_limited");
    assert_eq!(
        out.attempted,
        vec![
            "openai/primary-tools".to_string(),
            "openai/secondary-tools".to_string()
        ]
    );
    assert!(!out.attempted.iter().any(|m| m == "openai/no-tools"));
}

#[tokio::test]
async fn non_tool_fallback_is_skipped_for_tool_use() {
    let cfg = load_ai_config(&profile()).expect("cfg");
    let provider = Arc::new(ScriptedProvider {
        always_rate_limit: true,
        models: Mutex::new(Vec::new()),
    });
    let gateway = ModelGateway::new(cfg)
        .expect("gw")
        .with_provider("openai", provider.clone());

    let err = gateway
        .complete(
            Purpose::ToolUse,
            CompletionRequest {
                model: String::new(),
                messages: vec![message(MessageRole::User, "x")],
                tools: vec![ToolSpec {
                    name: "demo.query".into(),
                    description: "q".into(),
                    parameters: json!({}),
                }],
                json_schema: None,
                max_tokens: None,
            },
        )
        .await
        .expect_err("must not use no-tools");

    assert!(matches!(
        err,
        GatewayError::Provider(ProviderError::RateLimited)
    ));
    let models = provider.models.lock().expect("poison").clone();
    assert!(models.iter().all(|m| m != "openai/no-tools"));
    assert!(models.iter().any(|m| m == "openai/primary-tools"));
    assert!(models.iter().any(|m| m == "openai/secondary-tools"));
}
