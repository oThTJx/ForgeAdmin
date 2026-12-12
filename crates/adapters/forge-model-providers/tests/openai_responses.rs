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
use forge_model_providers::{GuardedHttpClient, OpenAiResponsesAdapter};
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
        id: "openai".into(),
        preset_id: Some("openai".into()),
        display_name: "OpenAI".into(),
        base_url: base.into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: "resp".into(),
        alias: "resp".into(),
        connection_id: "openai".into(),
        upstream_model: "gpt-4.1".into(),
        operation: OperationKind::Chat,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("openai_responses"),
            endpoint_path: "/responses".into(),
            method: HttpMethod::Post,
            stream_path: Some("/responses".into()),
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
        secret: SecretString::new("sk-test"),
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
async fn maps_instructions_input_tools_and_structured_output() {
    let app = Router::new().route(
        "/responses",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["model"], "gpt-4.1");
            assert_eq!(body["instructions"], "be brief");
            assert_eq!(body["input"][0]["role"], "user");
            assert_eq!(body["input"][0]["content"][0]["type"], "input_text");
            assert_eq!(body["input"][0]["content"][1]["type"], "input_image");
            assert_eq!(body["input"][1]["type"], "function_call_output");
            assert_eq!(body["tools"][0]["name"], "lookup");
            assert_eq!(body["text"]["format"]["type"], "json_schema");
            assert_eq!(body["previous_response_id"], "resp_prev");
            assert_eq!(body["max_output_tokens"], 128);

            let mut headers = HeaderMap::new();
            headers.insert("x-request-id", HeaderValue::from_static("hdr"));
            (
                StatusCode::OK,
                headers,
                Json(json!({
                    "id": "resp_1",
                    "status": "completed",
                    "output": [
                        {
                            "type": "message",
                            "content": [{"type": "output_text", "text": "done"}]
                        },
                        {
                            "type": "function_call",
                            "call_id": "call_9",
                            "name": "lookup",
                            "arguments": "{\"q\":1}"
                        }
                    ],
                    "usage": {
                        "input_tokens": 9,
                        "output_tokens": 4
                    }
                })),
            )
        }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiResponsesAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = fixture(&format!("http://{addr}"));
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![
            ChatItem::Message {
                role: MessageRole::System,
                content: vec![ContentPart::Text {
                    text: "be brief".into(),
                }],
            },
            ChatItem::Message {
                role: MessageRole::User,
                content: vec![
                    ContentPart::Text {
                        text: "describe".into(),
                    },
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
            ChatItem::ToolResult {
                call_id: "call_8".into(),
                output: json!("ok"),
            },
        ],
        prompt: None,
        tools: vec![ToolSpec {
            name: "lookup".into(),
            description: "lookup".into(),
            parameters: json!({"type":"object"}),
        }],
        params: forge_module_ai_api::CommonParams {
            max_output_tokens: Some(128),
            response_schema: Some(json!({"type":"object"})),
            ..Default::default()
        },
        provider_options: json!({"openai.previous_response_id": "resp_prev"}),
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

    assert_eq!(outcome.provider_request_id.as_deref(), Some("resp_1"));
    assert_eq!(outcome.finish_reason.as_deref(), Some("completed"));
    assert_eq!(outcome.usage.input_tokens, 9);
    assert_eq!(outcome.usage.output_tokens, 4);
    match outcome.output {
        ModelOutput::Chat { text, items } => {
            assert_eq!(text.as_deref(), Some("done"));
            assert!(items.iter().any(|i| matches!(
                i,
                ChatItem::ToolCall { call_id, name, .. }
                    if call_id == "call_9" && name == "lookup"
            )));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn stream_finishes_with_usage() {
    let app = Router::new().route(
        "/responses",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["stream"], true);
            let payload = concat!(
                "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_s\"}}\n\n",
                "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hi\"}\n\n",
                "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_s\",\"status\":\"completed\",\"usage\":{\"input_tokens\":2,\"output_tokens\":1}}}\n\n",
            );
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/event-stream")
                .body(axum::body::Body::from(Bytes::from(payload)))
                .unwrap()
        }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiResponsesAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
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
    assert_eq!(text, "Hi");
    let (usage, finish_reason, id) = completed.unwrap();
    assert_eq!(usage.input_tokens, 2);
    assert_eq!(usage.output_tokens, 1);
    assert_eq!(finish_reason.as_deref(), Some("completed"));
    assert_eq!(id.as_deref(), Some("resp_s"));
}

#[tokio::test]
async fn rejects_reserved_overrides() {
    let adapter = OpenAiResponsesAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = fixture("http://127.0.0.1:9");
    let request = ModelRequest::Chat(ChatRequest {
        items: vec![ChatItem::Message {
            role: MessageRole::User,
            content: vec![ContentPart::Text { text: "x".into() }],
        }],
        prompt: None,
        tools: vec![],
        params: Default::default(),
        provider_options: json!({"input": []}),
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
