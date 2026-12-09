//! Assistant consumers call RouteKey through AiGateway — never upstream models.

use std::sync::{Arc, Mutex};

use forge_assistant::{GatewayModelLoop, ModelLoop, ModelStep, ROUTE_ASSISTANT_OPERATOR_CHAT};
use forge_module_ai_api::{
    error_codes, AdapterId, AiError, AiFuture, AiGateway, AiStreamFuture, AttemptSummary,
    CallContext, ChatItem, ContentPart, InvocationOutcome, MediaJobFuture, MediaJobHandle,
    MessageRole, ModelInvocation, ModelOutput, ModelRequest, ModelResponse, OperationKind,
    RealtimeFuture, RealtimeInvocation, ResolvedInvocation, RouteKey, Usage,
};
use serde_json::json;

struct RecordingGateway {
    last_route: Mutex<Option<String>>,
    last_upstream_hint: Mutex<Option<String>>,
    mode: Mode,
}

enum Mode {
    ToolCall,
    MissingRoute,
}

impl RecordingGateway {
    fn tool_call() -> Self {
        Self {
            last_route: Mutex::new(None),
            last_upstream_hint: Mutex::new(None),
            mode: Mode::ToolCall,
        }
    }

    fn missing_route() -> Self {
        Self {
            last_route: Mutex::new(None),
            last_upstream_hint: Mutex::new(None),
            mode: Mode::MissingRoute,
        }
    }
}

impl AiGateway for RecordingGateway {
    fn invoke<'a>(&'a self, _ctx: CallContext, invocation: ModelInvocation) -> AiFuture<'a> {
        *self.last_route.lock().expect("route") = Some(invocation.route.as_str().to_string());
        // Product code must not smuggle a provider URL / upstream model into the request.
        if let ModelRequest::Chat(chat) = &invocation.request {
            let blob = serde_json::to_string(chat).unwrap_or_default();
            if blob.contains("api.openai.com") || blob.contains("gpt-4o") {
                *self.last_upstream_hint.lock().expect("hint") = Some(blob);
            }
        }
        Box::pin(async move {
            match self.mode {
                Mode::MissingRoute => Err(AiError::route_not_found(&invocation.route)),
                Mode::ToolCall => Ok(InvocationOutcome::Completed(ModelResponse {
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
                })),
            }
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
async fn assistant_calls_configured_route_key_not_upstream_model() {
    let gw = Arc::new(RecordingGateway::tool_call());
    let model = GatewayModelLoop::operator_chat(gw.clone());
    assert_eq!(model.route().as_str(), ROUTE_ASSISTANT_OPERATOR_CHAT);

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

    let route = gw.last_route.lock().expect("route").clone().expect("seen");
    assert_eq!(route, ROUTE_ASSISTANT_OPERATOR_CHAT);
    assert!(
        gw.last_upstream_hint.lock().expect("hint").is_none(),
        "request must not name provider URL or upstream model"
    );
    // RouteKey is the only selection signal — not a Purpose enum or model id.
    assert!(RouteKey::parse(route.as_str()).is_ok());
}

#[tokio::test]
async fn missing_route_fails_closed_without_provider_fallback() {
    let gw = Arc::new(RecordingGateway::missing_route());
    let model = GatewayModelLoop::new(
        gw.clone(),
        RouteKey::parse("assistant.operator.chat").unwrap(),
    );

    let err = model
        .next("hello", &[])
        .await
        .expect_err("missing route must fail");
    assert!(
        err.contains(error_codes::AI_ROUTE_NOT_FOUND),
        "expected route-not-found, got {err}"
    );
    assert!(
        !err.to_lowercase().contains("http"),
        "must not fall back to a raw provider URL: {err}"
    );
    let route = gw.last_route.lock().expect("route").clone().expect("seen");
    assert_eq!(route, "assistant.operator.chat");
}

#[tokio::test]
async fn chat_message_maps_text_output() {
    struct TextGateway;
    impl AiGateway for TextGateway {
        fn invoke<'a>(&'a self, _ctx: CallContext, invocation: ModelInvocation) -> AiFuture<'a> {
            Box::pin(async move {
                Ok(InvocationOutcome::Completed(ModelResponse {
                    invocation_id: "inv".into(),
                    route: invocation.route,
                    operation: OperationKind::Chat,
                    output: ModelOutput::Chat {
                        items: vec![ChatItem::Message {
                            role: MessageRole::Assistant,
                            content: vec![ContentPart::Text {
                                text: "pong".into(),
                            }],
                        }],
                        text: Some("pong".into()),
                    },
                    resolved: ResolvedInvocation {
                        deployment_id: "d".into(),
                        provider_connection_id: "c".into(),
                        credential_id: None,
                        upstream_model: "m".into(),
                        protocol: AdapterId::new("openai_chat"),
                        prompt_key: None,
                        prompt_version: None,
                        prompt_hash: None,
                        route_version: 1,
                        control_plane_version: 1,
                    },
                    usage: Usage::default(),
                    attempts: Vec::new(),
                    finish_reason: Some("stop".into()),
                }))
            })
        }

        fn stream<'a>(
            &'a self,
            _ctx: CallContext,
            _invocation: ModelInvocation,
        ) -> AiStreamFuture<'a> {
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

    let model = GatewayModelLoop::operator_chat(Arc::new(TextGateway));
    let step = model.next("ping", &[]).await.expect("ok");
    assert!(matches!(step, ModelStep::Message(ref s) if s == "pong"));
}
