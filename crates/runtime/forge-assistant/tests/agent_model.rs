//! AiGateway ↔ agent ModelGateway protocol mapping (Task 5).

use std::sync::{Arc, Mutex};

use forge_agent::{
    AgentApprovalPolicy, AgentMessage, AgentRole, ModelGateway, ModelRequest, ToolOrigin,
    ToolSchema,
};
use forge_assistant::{call_context_from, to_chat_request, GatewayAgentModel};
use forge_module_ai_api::{
    AdapterId, AiError, AiFuture, AiGateway, AiStreamFuture, AttemptSummary, CallContext, ChatItem,
    ContentPart, InvocationOutcome, MediaJobFuture, MediaJobHandle, MessageRole, ModelInvocation,
    ModelOutput, ModelResponse as AiModelResponse, OperationKind, RealtimeFuture,
    RealtimeInvocation, ResolvedInvocation, RouteKey, Usage,
};
use serde_json::json;

struct RecordingGateway {
    last_ctx: Mutex<Option<CallContext>>,
    last_tools: Mutex<Option<Vec<forge_module_ai_api::ToolSpec>>>,
    response_items: Mutex<Vec<ChatItem>>,
    response_text: Mutex<Option<String>>,
}

impl RecordingGateway {
    fn new(items: Vec<ChatItem>, text: Option<String>) -> Self {
        Self {
            last_ctx: Mutex::new(None),
            last_tools: Mutex::new(None),
            response_items: Mutex::new(items),
            response_text: Mutex::new(text),
        }
    }
}

impl AiGateway for RecordingGateway {
    fn invoke<'a>(&'a self, ctx: CallContext, invocation: ModelInvocation) -> AiFuture<'a> {
        Box::pin(async move {
            *self.last_ctx.lock().expect("poison") = Some(ctx);
            match &invocation.request {
                forge_module_ai_api::ModelRequest::Chat(chat) => {
                    *self.last_tools.lock().expect("poison") = Some(chat.tools.clone());
                }
                _ => {
                    return Err(AiError::unsupported_operation(OperationKind::Chat));
                }
            }
            let items = self.response_items.lock().expect("poison").clone();
            let text = self.response_text.lock().expect("poison").clone();
            Ok(InvocationOutcome::Completed(Box::new(AiModelResponse {
                invocation_id: "inv_1".into(),
                route: invocation.route,
                operation: OperationKind::Chat,
                output: ModelOutput::Chat { items, text },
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
                usage: Usage {
                    input_tokens: 3,
                    output_tokens: 5,
                    ..Usage::default()
                },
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
            })))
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

    fn poll_media<'a>(&'a self, _ctx: CallContext, _handle: MediaJobHandle) -> MediaJobFuture<'a> {
        Box::pin(async {
            Err(AiError::unsupported_operation(
                OperationKind::VideoGeneration,
            ))
        })
    }
}

fn transfer_tool() -> ToolSchema {
    ToolSchema::from_parts(
        "payment.refund",
        "Refund a payment",
        json!({
            "type": "object",
            "properties": {
                "order_id": {"type": "string"}
            },
            "required": ["order_id"],
            "additionalProperties": false
        }),
        None,
        ToolOrigin::Capability {
            id: "payment.refund".into(),
            version: "1.2.3".parse().expect("semver"),
        },
        AgentApprovalPolicy::ConfirmByActor,
        "payment.refund",
        "Mutating",
        "LocalKey",
    )
}

fn sample_request(tools: Vec<ToolSchema>) -> ModelRequest {
    let tool = tools.first().cloned().unwrap_or_else(transfer_tool);
    ModelRequest {
        run_id: "run-1".into(),
        turn: 2,
        system: Some("system prompt".into()),
        messages: vec![
            AgentMessage::user("please refund"),
            AgentMessage::assistant_with_calls(
                "calling tools",
                vec![forge_agent::PendingToolCall {
                    tool_call_key: forge_agent::ToolCallKey::new(1, "c1"),
                    provider_call_id: "c1".into(),
                    name: tool.name.clone(),
                    arguments: json!({"order_id": "A"}),
                    schema_hash: tool.fingerprint.schema_hash.clone(),
                    approval: tool.approval,
                    origin: tool.fingerprint.origin.clone(),
                }],
            ),
            AgentMessage::tool("c1", &tool.name, r#"{"ok":true}"#),
        ],
        tools,
        metadata: json!({
            "request_id": "req-9",
            "trace_id": "trace-9",
            "actor_id": "user-1",
            "tenant_id": "tenant-a",
            "deadline_unix_ms": 1_700_000_000_000u64,
            "idempotency_key": "idem-1"
        }),
    }
}

#[test]
fn history_roles_and_tool_results_map_exactly() {
    let tool = transfer_tool();
    let req = sample_request(vec![tool.clone()]);
    let chat = to_chat_request(&req).expect("chat");
    assert!(matches!(
        &chat.items[0],
        ChatItem::Message {
            role: MessageRole::System,
            ..
        }
    ));
    assert!(matches!(
        &chat.items[1],
        ChatItem::Message {
            role: MessageRole::User,
            ..
        }
    ));
    assert!(matches!(
        &chat.items[2],
        ChatItem::Message {
            role: MessageRole::Assistant,
            ..
        }
    ));
    assert!(matches!(
        &chat.items[3],
        ChatItem::ToolCall {
            call_id,
            name,
            ..
        } if call_id == "c1" && name == "payment.refund"
    ));
    assert!(matches!(
        &chat.items[4],
        ChatItem::ToolResult {
            call_id,
            output
        } if call_id == "c1" && output == &json!({"ok": true})
    ));
    assert_eq!(chat.tools.len(), 1);
    assert_eq!(chat.tools[0].parameters, tool.parameters);
    assert_eq!(chat.tools[0].parameters["additionalProperties"], false);
}

#[test]
fn call_context_carries_trusted_metadata() {
    let req = sample_request(vec![transfer_tool()]);
    let ctx = call_context_from(&req);
    assert_eq!(ctx.request_id, "req-9");
    assert_eq!(ctx.trace_id, "trace-9");
    assert_eq!(ctx.run_id.as_deref(), Some("run-1"));
    assert_eq!(ctx.actor_id.as_deref(), Some("user-1"));
    assert_eq!(ctx.tenant_id.as_deref(), Some("tenant-a"));
    assert_eq!(ctx.deadline_unix_ms, Some(1_700_000_000_000));
    assert_eq!(ctx.idempotency_key.as_deref(), Some("idem-1"));
}

#[tokio::test]
async fn complete_maps_two_tool_calls_preserving_ids_approval_and_origin() {
    let tool = transfer_tool();
    let gateway = Arc::new(RecordingGateway::new(
        vec![
            ChatItem::Message {
                role: MessageRole::Assistant,
                content: vec![ContentPart::Text {
                    text: "working".into(),
                }],
            },
            ChatItem::ToolCall {
                call_id: "c1".into(),
                name: "payment.refund".into(),
                arguments: json!({"order_id": "A"}),
            },
            ChatItem::ToolCall {
                call_id: "c2".into(),
                name: "payment.refund".into(),
                arguments: json!({"order_id": "B"}),
            },
        ],
        None,
    ));
    let model = GatewayAgentModel::new(
        gateway.clone(),
        RouteKey::parse("assistant.operator.chat").unwrap(),
    );
    let req = sample_request(vec![tool.clone()]);
    let response = model.complete(&req).await.expect("complete");
    assert_eq!(response.message.role, AgentRole::Assistant);
    assert_eq!(response.message.content, "working");
    assert_eq!(response.tool_calls.len(), 2);
    assert_eq!(response.tool_calls[0].provider_call_id, "c1");
    assert_eq!(response.tool_calls[1].provider_call_id, "c2");
    assert_eq!(
        response.tool_calls[0].approval,
        AgentApprovalPolicy::ConfirmByActor
    );
    assert_eq!(
        response.tool_calls[0].origin,
        ToolOrigin::Capability {
            id: "payment.refund".into(),
            version: "1.2.3".parse().expect("semver"),
        }
    );
    assert_eq!(
        response.tool_calls[0].schema_hash,
        tool.fingerprint.schema_hash
    );
    assert_eq!(response.message.tool_calls.len(), 2);

    let tools = gateway.last_tools.lock().expect("poison").clone().unwrap();
    assert_eq!(tools[0].parameters["additionalProperties"], false);
    let ctx = gateway.last_ctx.lock().expect("poison").clone().unwrap();
    assert_eq!(ctx.actor_id.as_deref(), Some("user-1"));
    assert_eq!(ctx.tenant_id.as_deref(), Some("tenant-a"));
    assert_eq!(ctx.run_id.as_deref(), Some("run-1"));
}

#[tokio::test]
async fn malformed_responses_fail_closed() {
    let tool = transfer_tool();
    let route = RouteKey::parse("assistant.operator.chat").unwrap();

    let gw = Arc::new(RecordingGateway::new(
        vec![ChatItem::ToolCall {
            call_id: "".into(),
            name: "payment.refund".into(),
            arguments: json!({"order_id": "A"}),
        }],
        None,
    ));
    let err = GatewayAgentModel::new(gw, route.clone())
        .complete(&sample_request(vec![tool.clone()]))
        .await
        .expect_err("missing id");
    assert!(err.to_string().contains("call id"));

    let gw = Arc::new(RecordingGateway::new(
        vec![ChatItem::ToolCall {
            call_id: "c9".into(),
            name: "unknown.tool".into(),
            arguments: json!({}),
        }],
        None,
    ));
    let err = GatewayAgentModel::new(gw, route.clone())
        .complete(&sample_request(vec![tool.clone()]))
        .await
        .expect_err("unknown");
    assert!(err.to_string().contains("unknown tool"));

    let gw = Arc::new(RecordingGateway::new(
        vec![
            ChatItem::ToolCall {
                call_id: "c1".into(),
                name: "payment.refund".into(),
                arguments: json!({"order_id": "A"}),
            },
            ChatItem::ToolCall {
                call_id: "c1".into(),
                name: "payment.refund".into(),
                arguments: json!({"order_id": "B"}),
            },
        ],
        None,
    ));
    let err = GatewayAgentModel::new(gw, route)
        .complete(&sample_request(vec![tool]))
        .await
        .expect_err("dup");
    assert!(err.to_string().contains("duplicate"));
}

#[test]
fn call_context_carries_the_tenant_product_instance() {
    let mut request = sample_request(vec![]);
    request.metadata = json!({
        "request_id": "req-1",
        "trace_id": "trace-1",
        "tenant_id": "acme",
        "tenant_product_id": "acme:mall",
    });
    let ctx = call_context_from(&request);
    assert_eq!(ctx.tenant_product_id.as_deref(), Some("acme:mall"));

    let mut without = sample_request(vec![]);
    without.metadata = json!({ "tenant_id": "acme" });
    assert!(call_context_from(&without).tenant_product_id.is_none());
}
