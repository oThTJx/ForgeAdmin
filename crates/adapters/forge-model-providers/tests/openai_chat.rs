use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use forge_model::{
    AdapterCall, AdapterRegistry, AdapterStreamEvent, ConformanceState, CredentialLease,
    EndpointBinding, HttpMethod, ModelDeployment, OperationCapabilities, ParameterOverrides,
    ProviderAdapter, ProviderConnection,
};
use forge_model_providers::{register_builtins, GuardedHttpClient, OpenAiChatAdapter};
use forge_module_ai_api::{
    AdapterId, BillingScheme, ChatItem, ChatRequest, ContentPart, MessageRole, ModelOutput,
    ModelRequest, OperationKind, ToolSpec,
};
use forge_secret::SecretString;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::net::TcpListener;

fn deployment(base_path: &str) -> (ProviderConnection, ModelDeployment, CredentialLease) {
    let connection = ProviderConnection {
        id: "openai".into(),
        preset_id: Some("openai".into()),
        display_name: "OpenAI".into(),
        base_url: base_path.into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: "gpt".into(),
        alias: "gpt".into(),
        connection_id: "openai".into(),
        upstream_model: "gpt-4.1-mini".into(),
        operation: OperationKind::Chat,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("openai_chat"),
            endpoint_path: "/chat/completions".into(),
            method: HttpMethod::Post,
            stream_path: Some("/chat/completions".into()),
        },
        capabilities: OperationCapabilities {
            tools: true,
            json_schema: true,
            streaming: true,
            vision: true,
            context_window: 128_000,
            max_output_tokens: 8192,
            ..OperationCapabilities::default()
        },
        billing: BillingScheme::Tokens {
            input_per_million: 1.0,
            output_per_million: 1.0,
            cached_input_per_million: None,
        },
        default_params: ParameterOverrides::default(),
        conformance: ConformanceState::Passed,
    };
    let credential = CredentialLease {
        credential_id: "cred-1".into(),
        secret: SecretString::new("sk-test"),
    };
    (connection, deployment, credential)
}

async fn spawn(app: Router) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, handle)
}

#[tokio::test]
async fn maps_tool_calls_and_usage() {
    let app = Router::new().route(
        "/chat/completions",
        post(|headers: HeaderMap, Json(body): Json<Value>| async move {
            assert!(headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap()
                .starts_with("Bearer sk-test"));
            assert_eq!(body["model"], "gpt-4.1-mini");
            assert_eq!(body["messages"][0]["role"], "user");
            assert_eq!(body["tools"][0]["function"]["name"], "lookup");
            assert!(body.get("stream").is_none());

            let mut headers = HeaderMap::new();
            headers.insert(
                "x-ratelimit-remaining-requests",
                HeaderValue::from_static("7"),
            );
            headers.insert("x-request-id", HeaderValue::from_static("hdr-req"));
            (
                StatusCode::OK,
                headers,
                Json(json!({
                    "id": "chatcmpl-1",
                    "choices": [{
                        "finish_reason": "tool_calls",
                        "message": {
                            "role": "assistant",
                            "content": null,
                            "tool_calls": [{
                                "id": "call_1",
                                "type": "function",
                                "function": {
                                    "name": "lookup",
                                    "arguments": "{\"q\":\"forge\"}"
                                }
                            }]
                        }
                    }],
                    "usage": {
                        "prompt_tokens": 11,
                        "completion_tokens": 5,
                        "prompt_tokens_details": { "cached_tokens": 2 },
                        "completion_tokens_details": { "reasoning_tokens": 1 }
                    }
                })),
            )
        }),
    );
    let (addr, _handle) = spawn(app).await;
    let adapter = OpenAiChatAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = deployment(&format!("http://{addr}"));
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text {
                text: "find forge".into(),
            }],
        }],
        prompt: None,
        tools: vec![ToolSpec {
            name: "lookup".into(),
            description: "lookup".into(),
            parameters: json!({"type":"object"}),
        }],
        params: Default::default(),
        provider_options: Value::Null,
        prompt_vars: Default::default(),
    });
    let outcome = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap();

    assert_eq!(outcome.finish_reason.as_deref(), Some("tool_calls"));
    assert_eq!(outcome.provider_request_id.as_deref(), Some("chatcmpl-1"));
    assert_eq!(outcome.usage.input_tokens, 11);
    assert_eq!(outcome.usage.output_tokens, 5);
    assert_eq!(outcome.usage.cached_input_tokens, 2);
    assert_eq!(outcome.usage.reasoning_tokens, 1);
    assert_eq!(outcome.feedback.remaining_requests, Some(7));
    match outcome.output {
        ModelOutput::Chat { items, text } => {
            assert!(text.is_none());
            assert_eq!(items.len(), 1);
            match &items[0] {
                ChatItem::ToolCall {
                    call_id,
                    name,
                    arguments,
                } => {
                    assert_eq!(call_id, "call_1");
                    assert_eq!(name, "lookup");
                    assert_eq!(arguments["q"], "forge");
                }
                other => panic!("unexpected item: {other:?}"),
            }
        }
        other => panic!("unexpected output: {other:?}"),
    }
}

#[tokio::test]
async fn route_param_overrides_beat_deployment_defaults() {
    let app = Router::new().route(
        "/chat/completions",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["temperature"], 0.3);
            assert_eq!(body["max_tokens"], 512);
            assert_eq!(body["top_p"], 0.8);
            assert_eq!(body["reasoning_effort"], "low");
            assert!(body.get("enable_thinking").is_none());
            Json(json!({
                "id": "chatcmpl-params",
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "ok" }
                }],
                "usage": { "prompt_tokens": 1, "completion_tokens": 1 }
            }))
        }),
    );
    let (addr, _handle) = spawn(app).await;
    let adapter = OpenAiChatAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, mut deployment, credential) = deployment(&format!("http://{addr}"));
    deployment.default_params = ParameterOverrides {
        temperature: Some(0.1),
        max_output_tokens: Some(128),
        top_p: Some(0.5),
        reasoning: Some(json!({"enabled": false})),
        ..Default::default()
    };
    let route_params = ParameterOverrides {
        temperature: Some(0.3),
        max_output_tokens: Some(512),
        top_p: Some(0.8),
        reasoning: Some(json!({"enabled": true, "effort": "low"})),
        ..Default::default()
    };
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text { text: "hi".into() }],
        }],
        prompt: None,
        tools: vec![],
        params: Default::default(),
        provider_options: Value::Null,
        prompt_vars: Default::default(),
    });
    let outcome = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &route_params,
            meta: Default::default(),
        })
        .await
        .unwrap();
    assert_eq!(outcome.finish_reason.as_deref(), Some("stop"));
}

#[tokio::test]
async fn reasoning_disabled_omits_effort_fields() {
    let app = Router::new().route(
        "/chat/completions",
        post(|Json(body): Json<Value>| async move {
            assert!(body.get("reasoning_effort").is_none());
            Json(json!({
                "id": "chatcmpl-no-think",
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "ok" }
                }],
                "usage": { "prompt_tokens": 1, "completion_tokens": 1 }
            }))
        }),
    );
    let (addr, _handle) = spawn(app).await;
    let adapter = OpenAiChatAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = deployment(&format!("http://{addr}"));
    let route_params = ParameterOverrides {
        reasoning: Some(json!({"enabled": false})),
        ..Default::default()
    };
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text { text: "hi".into() }],
        }],
        prompt: None,
        tools: vec![],
        params: Default::default(),
        provider_options: Value::Null,
        prompt_vars: Default::default(),
    });
    adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &route_params,
            meta: Default::default(),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn rejects_reserved_provider_option_overrides() {
    let adapter = OpenAiChatAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = deployment("http://127.0.0.1:9");
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text { text: "hi".into() }],
        }],
        prompt: None,
        tools: vec![],
        params: Default::default(),
        provider_options: json!({ "model": "evil" }),
        prompt_vars: Default::default(),
    });
    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
    assert!(err.message().contains("reserved"));

    for key in ["messages", "input", "prompt", "stream"] {
        let request = ModelRequest::Chat(ChatRequest {
            items: vec![ChatItem::Message {
                role: MessageRole::User,
                content: vec![ContentPart::Text { text: "hi".into() }],
            }],
            prompt: None,
            tools: vec![],
            params: Default::default(),
            provider_options: json!({ key: true }),
            prompt_vars: Default::default(),
        });
        let err = adapter
            .invoke(AdapterCall {
                connection: &connection,
                deployment: &deployment,
                endpoint: &deployment.endpoint,
                credential: &credential,
                request: &request,
                deadline: None,
                params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
                meta: Default::default(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.code(), "AI_INVALID_REQUEST", "key={key}");
    }
}

#[tokio::test]
async fn stream_finishes_with_usage() {
    let app = Router::new().route(
        "/chat/completions",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["stream"], true);
            assert_eq!(body["stream_options"]["include_usage"], true);
            let payload = concat!(
                "data: {\"id\":\"chatcmpl-stream\",\"choices\":[{\"delta\":{\"content\":\"Hel\"},\"finish_reason\":null}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":null}]}\n\n",
                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\n",
                "data: [DONE]\n\n",
            );
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/event-stream")
                .header("x-ratelimit-remaining-tokens", "42")
                .body(axum::body::Body::from(Bytes::from(payload)))
                .unwrap()
        }),
    );
    let (addr, _handle) = spawn(app).await;
    let adapter = OpenAiChatAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = deployment(&format!("http://{addr}"));
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text { text: "hi".into() }],
        }],
        prompt: None,
        tools: vec![],
        params: Default::default(),
        provider_options: Value::Null,
        prompt_vars: Default::default(),
    });
    let mut stream = adapter
        .stream(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap();

    let mut deltas = String::new();
    let mut completed = None;
    while let Some(event) = stream.next().await {
        match event.unwrap() {
            AdapterStreamEvent::TextDelta { text } => deltas.push_str(&text),
            AdapterStreamEvent::Completed {
                output,
                usage,
                feedback,
                finish_reason,
                provider_request_id,
            } => {
                completed = Some((output, usage, feedback, finish_reason, provider_request_id));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    assert_eq!(deltas, "Hello");
    let (output, usage, feedback, finish_reason, provider_request_id) = completed.unwrap();
    assert_eq!(finish_reason.as_deref(), Some("stop"));
    assert_eq!(provider_request_id.as_deref(), Some("chatcmpl-stream"));
    assert_eq!(usage.input_tokens, 3);
    assert_eq!(usage.output_tokens, 2);
    assert_eq!(feedback.remaining_tokens, Some(42));
    match *output {
        ModelOutput::Chat { text, .. } => assert_eq!(text.as_deref(), Some("Hello")),
        other => panic!("unexpected output: {other:?}"),
    }
}

#[test]
fn register_builtins_exposes_openai_chat() {
    let mut registry = AdapterRegistry::new();
    register_builtins(&mut registry).unwrap();
    let adapter = registry.get(&AdapterId::new("openai_chat")).unwrap();
    assert!(adapter.supports(OperationKind::Chat));
    assert!(!adapter.supports(OperationKind::Embedding));
    let _ = Arc::new(adapter);
}
