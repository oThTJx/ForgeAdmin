//! Budget / usage accounting (Plan 3A Task 5).

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};

use forge_compose::ProfileManifest;
use forge_model::{
    load_ai_config, Completion, CompletionRequest, Message, MessageRole, ModelGateway, Provider,
    ProviderError, Purpose, Requirements, Usage,
};

struct CountingProvider {
    hits: AtomicU32,
}

impl Provider for CountingProvider {
    fn complete<'a>(
        &'a self,
        req: CompletionRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Completion, ProviderError>> + Send + 'a>> {
        Box::pin(async move {
            self.hits.fetch_add(1, Ordering::SeqCst);
            Ok(Completion {
                content: format!("ok:{}", req.model),
                tool_calls: vec![],
                usage: Usage {
                    input_tokens: 10,
                    output_tokens: 5,
                },
            })
        })
    }
}

fn tiny_budget_cfg() -> forge_model::AiConfig {
    let profile: ProfileManifest = toml::from_str(
        r#"
name = "admin"
bundles = ["base"]

[ai]
default = "pricey"

[ai.limits]
max_cost_per_run_micros = 10000
max_tokens_per_call = 4096

[ai.purposes]
chat = "pricey"

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[[ai.models]]
id = "pricey"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 8000
cost_per_1k_input = 100.0
cost_per_1k_output = 100.0
"#,
    )
    .unwrap();
    load_ai_config(&profile).unwrap()
}

#[tokio::test]
async fn over_budget_rejects_before_provider() {
    let gateway = ModelGateway::new(tiny_budget_cfg()).unwrap();
    let provider = CountingProvider {
        hits: AtomicU32::new(0),
    };
    // Large prompt → estimate far above 10_000 micros at $100/1k.
    let big = "x".repeat(8_000);
    let req = CompletionRequest {
        model: String::new(),
        messages: vec![Message {
            role: MessageRole::User,
            content: big,
        }],
        tools: vec![],
        json_schema: None,
        max_tokens: Some(1000),
    };
    let err = gateway
        .complete(Purpose::Chat, req, Requirements::default(), &provider)
        .await
        .expect_err("budget");
    assert!(err.to_string().contains("budget"), "{err}");
    assert_eq!(provider.hits.load(Ordering::SeqCst), 0);
    assert!(gateway.budget.records().is_empty());
}

#[tokio::test]
async fn successful_call_records_usage() {
    let mut cfg = tiny_budget_cfg();
    cfg.limits.max_cost_per_run_micros = 50_000_000;
    // Cheap model for settle math.
    if let Some(m) = cfg.registry.get_mut("pricey") {
        m.cost_per_1k_input = 1.0;
        m.cost_per_1k_output = 1.0;
    }
    let gateway = ModelGateway::new(cfg).unwrap();
    let provider = CountingProvider {
        hits: AtomicU32::new(0),
    };
    let req = CompletionRequest {
        model: String::new(),
        messages: vec![Message {
            role: MessageRole::User,
            content: "hi".into(),
        }],
        tools: vec![],
        json_schema: None,
        max_tokens: Some(16),
    };
    let report = gateway
        .complete(Purpose::Chat, req, Requirements::default(), &provider)
        .await
        .expect("ok");
    assert_eq!(report.model.0, "pricey");
    assert_eq!(provider.hits.load(Ordering::SeqCst), 1);
    let rows = gateway.budget.records();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].model, "pricey");
    assert_eq!(rows[0].provider, "openai");
    assert_eq!(rows[0].input_tokens, 10);
    assert_eq!(rows[0].output_tokens, 5);
    assert!(rows[0].cost_micros > 0);
}
