//! OpenAI-compatible provider fixture tests (Plan 3A Task 2).

use std::sync::Arc;
use std::time::Duration;

use forge_model::{
    message, CompletionRequest, MessageRole, OpenAiCompatProvider, Provider, ProviderConfig,
    ProviderError, ToolSpec,
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn serve_once(body: &str, status_line: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let body = body.to_string();
    let status = status_line.to_string();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.expect("accept");
        let mut buf = vec![0u8; 4096];
        let _ = sock.read(&mut buf).await;
        let resp = format!(
            "{status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    format!("http://{addr}/v1")
}

#[tokio::test]
async fn tool_use_response_maps_tool_call_and_usage() {
    let payload = json!({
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
        "usage": { "prompt_tokens": 11, "completion_tokens": 7 }
    })
    .to_string();
    let base = serve_once(&payload, "HTTP/1.1 200 OK").await;
    let provider = OpenAiCompatProvider::new(
        &ProviderConfig {
            base_url: base,
            api_key_env: "OPENAI_API_KEY".into(),
            gateway_url: None,
        },
        "test-key",
    )
    .expect("provider");

    let completion = provider
        .complete(CompletionRequest {
            model: "openai/gpt-4o-mini".into(),
            messages: vec![message(MessageRole::User, "hi")],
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

    assert_eq!(completion.tool_calls.len(), 1);
    assert_eq!(completion.tool_calls[0].name, "demo.query");
    assert_eq!(completion.tool_calls[0].arguments, json!({"n": 1}));
    assert_eq!(completion.usage.input_tokens, 11);
    assert_eq!(completion.usage.output_tokens, 7);
}

#[tokio::test]
async fn http_429_maps_to_rate_limited() {
    let base = serve_once(r#"{"error":"slow down"}"#, "HTTP/1.1 429 Too Many Requests").await;
    let provider = Arc::new(
        OpenAiCompatProvider::new(
            &ProviderConfig {
                base_url: base,
                api_key_env: "OPENAI_API_KEY".into(),
                gateway_url: None,
            },
            "test-key",
        )
        .expect("provider"),
    );
    let err = provider
        .complete(CompletionRequest {
            model: "m".into(),
            messages: vec![message(MessageRole::User, "x")],
            tools: vec![],
            json_schema: None,
            max_tokens: None,
        })
        .await
        .expect_err("429");
    assert_eq!(err, ProviderError::RateLimited);
    // Keep the listener task from racing the drop.
    tokio::time::sleep(Duration::from_millis(20)).await;
}
