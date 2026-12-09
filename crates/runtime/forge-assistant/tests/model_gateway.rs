use std::sync::{Arc, Mutex};

use forge_assistant::{GatewayModelLoop, ModelLoop, ModelStep};
use forge_module_ai_api::{
    AdapterId, AiError, AiFuture, AiGateway, AiStreamFuture, AttemptSummary, CallContext, ChatItem,
    InvocationOutcome, MediaJobFuture, MediaJobHandle, ModelInvocation, ModelOutput, ModelRequest,
    ModelResponse, OperationKind, RealtimeFuture, RealtimeInvocation, ResolvedInvocation, Usage,
};
use serde_json::json;

struct FixedGateway {
    seen_tools: Arc<Mutex<Vec<String>>>,
}

impl AiGateway for FixedGateway {
    fn invoke<'a>(&'a self, _ctx: CallContext, invocation: ModelInvocation) -> AiFuture<'a> {
        if let ModelRequest::Chat(chat) = &invocation.request {
            *self.seen_tools.lock().expect("tools") =
                chat.tools.iter().map(|t| t.name.clone()).collect();
        }
        Box::pin(async move {
            Ok(InvocationOutcome::Completed(ModelResponse {
                invocation_id: "inv_1".into(),
                route: invocation.route,
                operation: OperationKind::Chat,
                output: ModelOutput::Chat {
                    items: vec![ChatItem::ToolCall {
                        call_id: "call-1".into(),
                        name: "orders.read".into(),
                        arguments: json!({"limit": 5}),
                    }],
                    text: None,
                },
                resolved: ResolvedInvocation {
                    deployment_id: "chat_default".into(),
                    provider_connection_id: "openai".into(),
                    credential_id: None,
                    upstream_model: "gpt-4o-mini".into(),
                    protocol: AdapterId::new("openai_chat"),
                    prompt_key: None,
                    prompt_version: None,
                    prompt_hash: None,
                    route_version: 1,
                    control_plane_version: 1,
                },
                usage: Usage::default(),
                attempts: vec![AttemptSummary {
                    deployment_id: "chat_default".into(),
                    credential_id: None,
                    status: "ok".into(),
                    error_code: None,
                    latency_ms: 1,
                    fallback_reason: None,
                    rate_delayed_ms: 0,
                }],
                finish_reason: Some("tool_calls".into()),
            }))
        })
    }

    fn stream<'a>(&'a self, _ctx: CallContext, _invocation: ModelInvocation) -> AiStreamFuture<'a> {
        Box::pin(async { Err(AiError::unsupported_operation(OperationKind::Chat)) })
    }

    fn open_realtime<'a>(
        &'a self,
        _ctx: CallContext,
        _invocation: RealtimeInvocation,
    ) -> RealtimeFuture<'a> {
        Box::pin(async { Err(AiError::unsupported_operation(OperationKind::Realtime)) })
    }

    fn poll_media<'a>(
        &'a self,
        _ctx: CallContext,
        _handle: MediaJobHandle,
    ) -> MediaJobFuture<'a> {
        Box::pin(async {
            Err(AiError::unsupported_operation(OperationKind::VideoGeneration))
        })
    }
}

#[tokio::test]
async fn gateway_model_loop_routes_tool_use_and_maps_tool_calls() {
    let seen_tools = Arc::new(Mutex::new(Vec::new()));
    let gateway = Arc::new(FixedGateway {
        seen_tools: Arc::clone(&seen_tools),
    });
    let model = GatewayModelLoop::operator_chat(gateway);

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

    let tools = seen_tools.lock().expect("tools").clone();
    assert_eq!(tools, vec!["orders.read".to_string()]);
}
