use std::net::SocketAddr;

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use forge_model::{
    AdapterCall, AdapterStreamEvent, ConformanceState, CredentialLease, EndpointBinding,
    HttpMethod, ModelDeployment, OperationCapabilities, ParameterOverrides, ProviderAdapter,
    ProviderConnection,
};
use forge_model_providers::{AnthropicMessagesAdapter, GuardedHttpClient};
use forge_module_ai_api::{
    AdapterId, BillingScheme, ChatItem, ChatRequest, ContentPart, MediaRef, MessageRole,
    ModelOutput, ModelRequest, OperationKind, ToolSpec,
};
use forge_secret::SecretString;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::net::TcpListener;

fn fixture(base: &str) -> (ProviderConnection, ModelDeployment, CredentialLease) {
    let connection = ProviderConnection {
        id: "anthropic".into(),
        preset_id: Some("anthropic".into()),
        display_name: "Anthropic".into(),
        base_url: base.into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: "claude".into(),
        alias: "claude".into(),
        connection_id: "anthropic".into(),
        upstream_model: "claude-sonnet-4-5".into(),
        operation: OperationKind::Chat,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("anthropic_messages"),
            endpoint_path: "/v1/messages".into(),
            method: HttpMethod::Post,
            stream_path: Some("/v1/messages".into()),
        },
        capabilities: OperationCapabilities {
            tools: true,
            json_schema: true,
            streaming: true,
            vision: true,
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
        credential_id: "c1".into(),
        secret: SecretString::new("sk-ant-test"),
    };
    (connection, deployment, credential)
}

async fn spawn(app: Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

#[tokio::test]
async fn maps_system_images_tools_and_usage() {
    let app = Router::new().route(
        "/v1/messages",
        post(|headers: HeaderMap, Json(body): Json<Value>| async move {
            assert_eq!(
                headers.get("x-api-key").and_then(|v| v.to_str().ok()),
                Some("sk-ant-test")
            );
            assert_eq!(
                headers
                    .get("anthropic-version")
                    .and_then(|v| v.to_str().ok()),
                Some("2023-06-01")
            );
            assert_eq!(body["model"], "claude-sonnet-4-5");
            assert_eq!(body["max_tokens"], 256);
            assert_eq!(body["system"], "sys");
            assert_eq!(body["messages"][0]["role"], "user");
            assert_eq!(body["messages"][0]["content"][0]["type"], "text");
            assert_eq!(body["messages"][0]["content"][1]["type"], "image");
            assert_eq!(body["messages"][1]["role"], "assistant");
            assert_eq!(body["messages"][1]["content"][0]["type"], "tool_use");
            assert_eq!(body["messages"][2]["content"][0]["type"], "tool_result");
            assert_eq!(body["tools"][0]["name"], "lookup");
            assert_eq!(body["tools"][0]["input_schema"]["type"], "object");

            let mut headers = HeaderMap::new();
            headers.insert(
                "anthropic-ratelimit-requests-remaining",
                HeaderValue::from_static("3"),
            );
            (
                StatusCode::OK,
                headers,
                Json(json!({
                    "id": "msg_1",
                    "stop_reason": "tool_use",
                    "content": [
                        {"type": "text", "text": "thinking"},
                        {
                            "type": "tool_use",
                            "id": "toolu_1",
                            "name": "lookup",
                            "input": {"q": "forge"}
                        }
                    ],
                    "usage": {
                        "input_tokens": 20,
                        "output_tokens": 8,
                        "cache_read_input_tokens": 2
                    }
                })),
            )
        }),
    );
    let addr = spawn(app).await;
    let adapter = AnthropicMessagesAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = fixture(&format!("http://{addr}"));
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![
            ChatItem::Message {
                role: MessageRole::System,
                content: vec![ContentPart::Text { text: "sys".into() }],
            },
            ChatItem::Message {
                role: MessageRole::User,
                content: vec![
                    ContentPart::Text { text: "see".into() },
                    ContentPart::Image {
                        source: MediaRef {
                            uri: "https://example.com/a.png".into(),
                            mime_type: Some("image/png".into()),
                            sha256: None,
                            expires_at_unix_ms: None,
                        },
                    },
                ],
            },
            ChatItem::ToolCall {
                call_id: "toolu_0".into(),
                name: "lookup".into(),
                arguments: json!({"q": "prev"}),
            },
            ChatItem::ToolResult {
                call_id: "toolu_0".into(),
                output: json!("result"),
            },
        ],
        prompt: None,
        tools: vec![ToolSpec {
            name: "lookup".into(),
            description: "lookup".into(),
            parameters: json!({"type":"object"}),
        }],
        params: forge_module_ai_api::CommonParams {
            max_output_tokens: Some(256),
            ..Default::default()
        },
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

    assert_eq!(outcome.provider_request_id.as_deref(), Some("msg_1"));
    assert_eq!(outcome.finish_reason.as_deref(), Some("tool_use"));
    assert_eq!(outcome.usage.input_tokens, 20);
    assert_eq!(outcome.usage.output_tokens, 8);
    assert_eq!(outcome.usage.cached_input_tokens, 2);
    assert_eq!(outcome.feedback.remaining_requests, Some(3));
    match outcome.output {
        ModelOutput::Chat { text, items } => {
            assert_eq!(text.as_deref(), Some("thinking"));
            assert!(items.iter().any(|i| matches!(
                i,
                ChatItem::ToolCall { call_id, name, .. }
                    if call_id == "toolu_1" && name == "lookup"
            )));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn stream_emits_text_and_final_usage() {
    let app = Router::new().route(
        "/v1/messages",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["stream"], true);
            let payload = concat!(
                "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_s\",\"usage\":{\"input_tokens\":5,\"output_tokens\":0}}}\n\n",
                "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Yo\"}}\n\n",
                "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
                "data: {\"type\":\"message_stop\"}\n\n",
            );
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/event-stream")
                .body(axum::body::Body::from(Bytes::from(payload)))
                .unwrap()
        }),
    );
    let addr = spawn(app).await;
    let adapter = AnthropicMessagesAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = fixture(&format!("http://{addr}"));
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

    let mut text = String::new();
    let mut completed = None;
    while let Some(ev) = stream.next().await {
        match ev.unwrap() {
            AdapterStreamEvent::TextDelta { text: d } => text.push_str(&d),
            AdapterStreamEvent::Completed {
                usage,
                finish_reason,
                provider_request_id,
                ..
            } => completed = Some((usage, finish_reason, provider_request_id)),
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(text, "Yo");
    let (usage, finish_reason, id) = completed.unwrap();
    assert_eq!(usage.input_tokens, 5);
    assert_eq!(usage.output_tokens, 1);
    assert_eq!(finish_reason.as_deref(), Some("end_turn"));
    assert_eq!(id.as_deref(), Some("msg_s"));
}

#[tokio::test]
async fn rejects_reserved_overrides() {
    let adapter = AnthropicMessagesAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = fixture("http://127.0.0.1:9");
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text { text: "x".into() }],
        }],
        prompt: None,
        tools: vec![],
        params: Default::default(),
        provider_options: json!({"messages": []}),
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
}
