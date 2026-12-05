//! Budgets and usage records (Plan 3A Task 5).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_compose::ProfileManifest;
use forge_model::{
    load_ai_config, message, Completion, CompletionRequest, GatewayError, MessageRole,
    ModelGateway, Provider, ProviderFuture, Purpose, Usage,
};

struct CountingProvider {
    hits: AtomicUsize,
}

impl Provider for CountingProvider {
    fn complete<'a>(&'a self, _req: CompletionRequest) -> ProviderFuture<'a> {
        self.hits.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            Ok(Completion {
                content: "ok".into(),
                tool_calls: vec![],
                usage: Usage {
                    input_tokens: 10,
                    output_tokens: 5,
                },
            })
        })
    }
}

fn profile(max_cost_micros: u64) -> ProfileManifest {
    let toml = format!(
        r#"
name = "admin"
bundles = ["base"]
[ai]
default = "openai/pricey"
[ai.purposes]
chat = "openai/pricey"
[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"
[ai.limits]
max_cost_per_run_micros = {max_cost_micros}
max_tokens_per_call = 8192
[[ai.models]]
id = "openai/pricey"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 128000
cost_per_1k_input = 10.0
cost_per_1k_output = 30.0
"#
    );
    toml::from_str(&toml).expect("profile")
}

#[tokio::test]
async fn over_budget_rejects_before_provider_call() {
    // $0.01 = 10_000 micros. Large prompt + high per-1k rates exceed reservation.
    let cfg = load_ai_config(&profile(10_000)).expect("cfg");
    let provider = Arc::new(CountingProvider {
        hits: AtomicUsize::new(0),
    });
    let gateway = ModelGateway::new(cfg)
        .expect("gw")
        .with_provider("openai", provider.clone())
        .with_run_id("run-1");

    let big = "x".repeat(8_000);
    let err = gateway
        .complete(
            Purpose::Chat,
            CompletionRequest {
                model: String::new(),
                messages: vec![message(MessageRole::User, big)],
                tools: vec![],
                json_schema: None,
                max_tokens: Some(4096),
            },
        )
        .await
        .expect_err("budget");

    assert_eq!(err, GatewayError::BudgetExceeded);
    assert_eq!(provider.hits.load(Ordering::SeqCst), 0);
    assert!(gateway.ledger().records().is_empty());
}

#[tokio::test]
async fn successful_call_records_model_and_cost() {
    let cfg = load_ai_config(&profile(5_000_000)).expect("cfg");
    let provider = Arc::new(CountingProvider {
        hits: AtomicUsize::new(0),
    });
    let gateway = ModelGateway::new(cfg)
        .expect("gw")
        .with_provider("openai", provider.clone())
        .with_run_id("run-2");

    let out = gateway
        .complete(
            Purpose::Chat,
            CompletionRequest {
                model: String::new(),
                messages: vec![message(MessageRole::User, "hi")],
                tools: vec![],
                json_schema: None,
                max_tokens: Some(16),
            },
        )
        .await
        .expect("ok");

    assert_eq!(provider.hits.load(Ordering::SeqCst), 1);
    let usage = out.usage.expect("usage");
    assert_eq!(usage.model, "openai/pricey");
    assert_eq!(usage.provider, "openai");
    assert_eq!(usage.input_tokens, 10);
    assert_eq!(usage.output_tokens, 5);
    assert!(usage.cost_micros > 0);
    assert_eq!(usage.run_id.as_deref(), Some("run-2"));
    assert_eq!(gateway.ledger().records().len(), 1);
    assert_eq!(gateway.ledger().spent_micros(), usage.cost_micros);
}
