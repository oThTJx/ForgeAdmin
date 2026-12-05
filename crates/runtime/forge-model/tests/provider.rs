//! OpenAI-compatible provider adapter tests (Plan 3A Task 2).

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use forge_model::{
    CompletionRequest, Message, MessageRole, OpenAiCompatProvider, Provider, ProviderError,
    ToolSpec,
};
use serde_json::json;
use tokio::sync::Mutex;

#[derive(Clone, Default)]
struct Fixture {
    hits: Arc<Mutex<u32>>,
    mode: Arc<Mutex<&'static str>>,
}

async fn chat(
    State(state): State<Fixture>,
    Json(_body): Json<serde_json::Value>,
) -> impl IntoResponse {
    *state.hits.lock().await += 1;
    match *state.mode.lock().await {
        "429" => StatusCode::TOO_MANY_REQUESTS.into_response(),
        _ => Json(json!({
            "choices": [{
                "message": {
                    "content": "",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "demo.query",
                            "arguments": "{\"n\":1}"
                        }
                    }]
                }
            }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 3 }
        }))
        .into_response(),
    }
}

async fn spawn_fixture(mode: &'static str) -> (SocketAddr, Fixture) {
    let state = Fixture {
        hits: Arc::new(Mutex::new(0)),
        mode: Arc::new(Mutex::new(mode)),
    };
    let app = Router::new()
        .route("/v1/chat/completions", post(chat))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, state)
}

#[tokio::test]
async fn tool_use_response_maps_call_and_usage() {
    let (addr, _) = spawn_fixture("ok").await;
    let provider = OpenAiCompatProvider::new(format!("http://{addr}/v1"), "test-key");
    let out = provider
        .complete(CompletionRequest {
            model: "openai/gpt-4o-mini".into(),
            messages: vec![Message {
                role: MessageRole::User,
                content: "hi".into(),
            }],
            tools: vec![ToolSpec {
                name: "demo.query".into(),
                description: "q".into(),
                parameters: json!({"type":"object"}),
            }],
            json_schema: None,
            max_tokens: Some(64),
        })
        .await
        .expect("complete");
    assert_eq!(out.tool_calls.len(), 1);
    assert_eq!(out.tool_calls[0].name, "demo.query");
    assert_eq!(out.tool_calls[0].arguments, json!({"n": 1}));
    assert_eq!(out.usage.input_tokens, 10);
    assert_eq!(out.usage.output_tokens, 3);
}

#[tokio::test]
async fn http_429_maps_to_rate_limited() {
    let (addr, _) = spawn_fixture("429").await;
    let provider = OpenAiCompatProvider::new(format!("http://{addr}/v1"), "test-key");
    let err = provider
        .complete(CompletionRequest {
            model: "m".into(),
            messages: vec![Message {
                role: MessageRole::User,
                content: "x".into(),
            }],
            tools: vec![],
            json_schema: None,
            max_tokens: None,
        })
        .await
        .expect_err("429");
    assert_eq!(err, ProviderError::RateLimited);
}
