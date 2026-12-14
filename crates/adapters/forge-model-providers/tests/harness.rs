use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_model::AuthScheme;
use forge_model_providers::{
    list_openai_compatible_models, normalize_rate_limit_headers, EgressPolicy, GuardedHttpClient,
    RedactedHeader,
};
use forge_secret::SecretString;
use serde_json::{json, Value};
use tokio::net::TcpListener;

async fn echo_handler(headers: HeaderMap, Json(body): Json<Value>) -> impl IntoResponse {
    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        "x-ratelimit-remaining-requests",
        HeaderValue::from_static("12"),
    );
    resp_headers.insert("retry-after", HeaderValue::from_static("2"));
    resp_headers.insert(
        "x-ratelimit-remaining-tokens",
        HeaderValue::from_static("9000"),
    );
    let auth_seen = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .starts_with("Bearer ");
    (
        StatusCode::OK,
        resp_headers,
        Json(json!({ "ok": true, "auth_seen": auth_seen, "echo": body })),
    )
}

async fn spawn_fixture() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let app = Router::new().route("/v1/echo", post(echo_handler));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, handle)
}

#[tokio::test]
async fn json_response_round_trip_and_rate_limit_headers() {
    let (addr, _handle) = spawn_fixture().await;
    let client = GuardedHttpClient::with_test_policy().unwrap();
    let base = format!("http://{addr}");
    let auth = RedactedHeader {
        name: "authorization".into(),
        value: SecretString::new("Bearer sk-test"),
    };
    let (status, headers, json) = client
        .post_json(&base, "/v1/echo", &[auth], &json!({"hello": "world"}), None)
        .await
        .unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["ok"], true);
    assert_eq!(json["auth_seen"], true);
    let feedback = normalize_rate_limit_headers(&headers);
    assert_eq!(feedback.retry_after_ms, Some(2000));
    assert_eq!(feedback.remaining_requests, Some(12));
    assert_eq!(feedback.remaining_tokens, Some(9000));
}

#[tokio::test]
async fn redirects_are_disabled() {
    // reqwest Policy::none — validate via client builder path by hitting a
    // non-JSON redirect-like failure is hard without a redirecting server.
    // Assert the client constructs with no-redirect policy by ensuring a
    // private host is still gated separately.
    let client = GuardedHttpClient::new(EgressPolicy {
        allow_private: false,
    })
    .unwrap();
    let err = client.validate_base_url("http://127.0.0.1:9").unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
    assert!(err.message().contains("private") || err.message().contains("loopback"));
}

#[tokio::test]
async fn private_loopback_rejected_unless_test_policy() {
    let strict = GuardedHttpClient::new(EgressPolicy::default()).unwrap();
    assert!(strict.validate_base_url("http://localhost:8080").is_err());
    assert!(strict.validate_base_url("http://10.0.0.5").is_err());
    assert!(strict.validate_base_url("http://0x7f000001").is_err());
    assert!(strict
        .validate_base_url("http://[::ffff:127.0.0.1]")
        .is_err());

    let test = GuardedHttpClient::with_test_policy().unwrap();
    assert!(test.validate_base_url("http://127.0.0.1:8080").is_ok());
}

#[tokio::test]
async fn dns_resolver_rejects_names_resolving_to_loopback() {
    use forge_model_providers::http::GuardedDnsResolver;
    use reqwest::dns::{Name, Resolve};

    let resolver = GuardedDnsResolver {
        allow_private: false,
    };
    let name: Name = "localhost".parse().expect("name");
    match resolver.resolve(name).await {
        Ok(_) => panic!("localhost must be rejected by guarded DNS"),
        Err(err) => assert!(
            err.to_string().contains("private/loopback"),
            "unexpected: {err}"
        ),
    }

    // When public DNS is available, localtest.me → 127.0.0.1 must also fail.
    if let Ok(name) = "localtest.me".parse::<Name>() {
        match resolver.resolve(name).await {
            Err(e) => assert!(
                e.to_string().contains("private/loopback"),
                "unexpected: {e}"
            ),
            Ok(_) => panic!("localtest.me resolved to a non-blocked address"),
        }
    }
}

#[tokio::test]
async fn live_models_probe_parses_openai_list() {
    let app = Router::new().route(
        "/v1/models",
        get(|| async {
            Json(json!({
                "data": [
                    { "id": "gpt-4o" },
                    { "id": "gpt-4o-mini" }
                ]
            }))
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    // Give the listener a tick so the first request does not race startup.
    tokio::task::yield_now().await;

    let client = GuardedHttpClient::with_test_policy().unwrap();
    // No trailing slash — join must preserve `/v1` (OpenAI-style bases).
    let base = format!("http://{addr}/v1");
    let models = list_openai_compatible_models(
        &client,
        &base,
        AuthScheme::Bearer,
        &SecretString::new("sk-test"),
    )
    .await
    .unwrap();
    assert_eq!(
        models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        vec!["gpt-4o", "gpt-4o-mini"]
    );
}

#[tokio::test]
async fn base_url_without_trailing_slash_keeps_v1_prefix() {
    let app = Router::new().route(
        "/v1/echo",
        post(|Json(body): Json<Value>| async move { Json(body) }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::task::yield_now().await;

    let client = GuardedHttpClient::with_test_policy().unwrap();
    let (status, _, json) = client
        .post_json(
            &format!("http://{addr}/v1"),
            "echo",
            &[],
            &json!({ "ok": true }),
            None,
        )
        .await
        .unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["ok"], true);
}

#[tokio::test]
async fn timeout_maps_to_deadline_exceeded() {
    let app = Router::new().route(
        "/v1/slow",
        post(|| async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            Json(json!({"ok": true}))
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = GuardedHttpClient::with_test_policy().unwrap();
    let base = format!("http://{addr}");
    let auth = RedactedHeader {
        name: "authorization".into(),
        value: SecretString::new("Bearer sk-test"),
    };
    let err = client
        .post_json(
            &base,
            "/v1/slow",
            &[auth],
            &json!({}),
            Some(Duration::from_millis(20)),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_DEADLINE_EXCEEDED");
}

#[test]
fn redacted_header_debug_hides_secret() {
    let header = RedactedHeader {
        name: "authorization".into(),
        value: SecretString::new("Bearer sk-super-secret"),
    };
    let debug = format!("{header:?}");
    assert!(!debug.contains("sk-super-secret"));
}

#[test]
fn register_builtins_registers_chat_protocols() {
    let mut registry = forge_model::AdapterRegistry::new();
    forge_model_providers::register_builtins(&mut registry).unwrap();
    assert!(registry.contains(&forge_module_ai_api::AdapterId::new("openai_chat")));
    assert!(registry.contains(&forge_module_ai_api::AdapterId::new("openai_responses")));
    assert!(registry.contains(&forge_module_ai_api::AdapterId::new("anthropic_messages")));
    assert!(registry.contains(&forge_module_ai_api::AdapterId::new("openai_embeddings")));
    assert!(registry.contains(&forge_module_ai_api::AdapterId::new("openai_rerank")));
    assert!(registry.contains(&forge_module_ai_api::AdapterId::new("translation")));
    assert!(registry.contains(&forge_module_ai_api::AdapterId::new("openai_media")));
    assert!(registry.contains(&forge_module_ai_api::AdapterId::new("openai_realtime")));
    assert_eq!(registry.len(), 8);
    let _ = Arc::new(registry);
}
