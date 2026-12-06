use forge_assistant::{GatewayModelLoop, ModelLoop, ModelStep};
use forge_model::{
    AiConfig, AiLimits, Completion, CompletionRequest, ModelCapabilities, ModelDescriptor,
    ModelGateway, ModelId, ModelRegistry, Provider, ProviderFuture, ToolCall, Usage,
};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct FixedProvider {
    seen: Arc<Mutex<Option<CompletionRequest>>>,
}

impl Provider for FixedProvider {
    fn complete<'a>(&'a self, req: CompletionRequest) -> ProviderFuture<'a> {
        *self.seen.lock().expect("seen") = Some(req);
        Box::pin(async move {
            Ok(Completion {
                content: String::new(),
                tool_calls: vec![ToolCall {
                    id: "call-1".into(),
                    name: "orders.read".into(),
                    arguments: json!({"limit": 5}),
                }],
                usage: Usage {
                    input_tokens: 10,
                    output_tokens: 2,
                },
            })
        })
    }
}

#[tokio::test]
async fn gateway_model_loop_routes_tool_use_and_maps_tool_calls() {
    let seen = Arc::new(Mutex::new(None));
    let provider = Arc::new(FixedProvider {
        seen: Arc::clone(&seen),
    });
    let mut registry = ModelRegistry::new();
    registry.insert(ModelDescriptor {
        id: "test/tool-model".into(),
        provider: "test".into(),
        capabilities: ModelCapabilities {
            tools: true,
            json_schema: true,
            vision: false,
            streaming: false,
        },
        context_window: 8_192,
        cost_per_1k_input: 0.0,
        cost_per_1k_output: 0.0,
    });
    let config = AiConfig {
        enabled: true,
        default: ModelId("test/tool-model".into()),
        purposes: HashMap::new(),
        providers: HashMap::new(),
        fallback: HashMap::new(),
        limits: AiLimits::default(),
        gateway_url: None,
        registry,
    };
    let gateway = ModelGateway::new(config)
        .expect("gateway")
        .with_provider("test", provider);
    let model = GatewayModelLoop::new(forge_kernel::HotSwap::shared(Arc::new(gateway)));

    let step = model
        .next("find recent orders", &["orders.read".into()])
        .await
        .expect("model step");
    match step {
        ModelStep::ToolCalls(calls) => {
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].name, "orders.read");
            assert_eq!(calls[0].arguments, json!({"limit": 5}));
        }
        other => panic!("expected tool call, got {other:?}"),
    }

    let req = seen.lock().expect("seen").clone().expect("request");
    assert_eq!(req.tools.len(), 1);
    assert_eq!(req.tools[0].name, "orders.read");
}
