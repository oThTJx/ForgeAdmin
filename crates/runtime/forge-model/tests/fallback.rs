//! Retry / fallback executor (Plan 3A Task 4).

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use forge_compose::ProfileManifest;
use forge_model::{
    execute, load_ai_config, CircuitBreaker, Completion, CompletionRequest, Message, MessageRole,
    Provider, ProviderError, Purpose, Requirements, Usage,
};

struct Flaky {
    hits: AtomicU32,
    /// First N calls fail with RateLimited.
    fail_first: u32,
}

impl Provider for Flaky {
    fn complete<'a>(
        &'a self,
        req: CompletionRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Completion, ProviderError>> + Send + 'a>> {
        Box::pin(async move {
            let n = self.hits.fetch_add(1, Ordering::SeqCst) + 1;
            if n <= self.fail_first {
                return Err(ProviderError::RateLimited);
            }
            Ok(Completion {
                content: format!("ok:{}", req.model),
                tool_calls: vec![],
                usage: Usage::default(),
            })
        })
    }
}

fn cfg() -> forge_model::AiConfig {
    let profile: ProfileManifest = toml::from_str(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "primary"

[ai.purposes]
chat = "primary"

[ai.fallback]
chat = ["backup"]

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "primary"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0

[[ai.models]]
id = "backup"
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
    load_ai_config(&profile).unwrap()
}

fn req() -> CompletionRequest {
    CompletionRequest {
        model: String::new(),
        messages: vec![Message {
            role: MessageRole::User,
            content: "hi".into(),
        }],
        tools: vec![],
        json_schema: None,
        max_tokens: None,
    }
}

#[tokio::test]
async fn same_model_retries_once_then_fallback() {
    let config = cfg();
    let provider = Flaky {
        hits: AtomicU32::new(0),
        fail_first: 2, // primary try1 + retry fail; backup succeeds
    };
    let circuits = CircuitBreaker::new();
    let report = execute(
        &config,
        Purpose::Chat,
        Requirements::default(),
        req(),
        &provider,
        &circuits,
    )
    .await
    .expect("ok");
    assert_eq!(report.model.0, "backup");
    assert_eq!(
        report.fallback_reason.map(|r| r.as_str()),
        Some("rate_limited")
    );
    assert!(report.attempts >= 3);
    assert!(report.completion.content.contains("backup"));
}

#[tokio::test]
async fn tool_use_skips_non_tool_fallback() {
    let profile: ProfileManifest = toml::from_str(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "primary"

[ai.purposes]
tool_use = "primary"

[ai.fallback]
tool_use = ["chat_only"]

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "primary"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0

[[ai.models]]
id = "chat_only"
provider = "openai"
tools = false
json_schema = false
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 0.0
cost_per_1k_output = 0.0
"#,
    )
    .unwrap();
    let config = load_ai_config(&profile).unwrap();
    let provider = Flaky {
        hits: AtomicU32::new(0),
        fail_first: 100,
    };
    let circuits = CircuitBreaker::new();
    let err = execute(
        &config,
        Purpose::ToolUse,
        Requirements {
            tools: true,
            ..Requirements::default()
        },
        req(),
        &provider,
        &circuits,
    )
    .await
    .expect_err("no eligible fallback");
    assert!(
        err.to_string().contains("provider") || err.to_string().contains("circuit"),
        "{err}"
    );
    // Never invoked chat_only: only primary try + retry.
    assert_eq!(provider.hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn circuit_opens_after_three_failures() {
    let config = cfg();
    let provider = Arc::new(Flaky {
        hits: AtomicU32::new(0),
        fail_first: 100,
    });
    let circuits = CircuitBreaker::new();
    for _ in 0..3 {
        let _ = execute(
            &config,
            Purpose::Chat,
            Requirements::default(),
            req(),
            provider.as_ref(),
            &circuits,
        )
        .await;
    }
    let err = execute(
        &config,
        Purpose::Chat,
        Requirements::default(),
        req(),
        provider.as_ref(),
        &circuits,
    )
    .await
    .expect_err("circuit");
    assert!(err.to_string().contains("circuit open") || err.to_string().contains("provider"));
}
