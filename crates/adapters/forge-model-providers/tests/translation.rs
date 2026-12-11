use std::net::SocketAddr;

use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use forge_model::{
    AdapterCall, ConformanceState, CredentialLease, EndpointBinding, HttpMethod, ModelDeployment,
    OperationCapabilities, ParameterOverrides, ProviderAdapter, ProviderConnection,
};
use forge_model_providers::{GuardedHttpClient, TranslationAdapter};
use forge_module_ai_api::{
    AdapterId, BillingScheme, GlossaryEntry, LanguageTag, ModelOutput, ModelRequest, OperationKind,
    PromptRef, TranslationRequest, TranslationSegment,
};
use forge_secret::SecretString;
use serde_json::{json, Value};
use tokio::net::TcpListener;

fn dedicated_fixture(base: &str) -> (ProviderConnection, ModelDeployment, CredentialLease) {
    let connection = ProviderConnection {
        id: "mt".into(),
        preset_id: None,
        display_name: "MT".into(),
        base_url: base.into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: "tr".into(),
        alias: "tr".into(),
        connection_id: "mt".into(),
        upstream_model: "translate-v1".into(),
        operation: OperationKind::Translation,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("translation"),
            endpoint_path: "/v1/translate".into(),
            method: HttpMethod::Post,
            stream_path: None,
        },
        capabilities: OperationCapabilities::default(),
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

fn chat_fixture(base: &str) -> (ProviderConnection, ModelDeployment, CredentialLease) {
    let (mut connection, mut deployment, credential) = dedicated_fixture(base);
    deployment.endpoint.endpoint_path = "/chat/completions".into();
    connection.id = "openai".into();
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

fn sample_request(preserve: bool) -> TranslationRequest {
    TranslationRequest {
        source_language: None,
        target_language: LanguageTag::new("zh"),
        segments: vec![
            TranslationSegment {
                id: "s1".into(),
                text: "Hello".into(),
            },
            TranslationSegment {
                id: "s2".into(),
                text: "World".into(),
            },
        ],
        glossary: vec![GlossaryEntry {
            source: "Hello".into(),
            target: "你好".into(),
        }],
        preserve_formatting: preserve,
        prompt: None,
    }
}

#[tokio::test]
async fn dedicated_maps_segments_glossary_and_detected_language() {
    let app = Router::new().route(
        "/v1/translate",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["target_language"], "zh");
            assert!(body.get("source_language").is_none());
            assert_eq!(body["segments"][0]["id"], "s1");
            assert_eq!(body["glossary"][0]["target"], "你好");
            assert_eq!(body["preserve_formatting"], true);
            (
                StatusCode::OK,
                Json(json!({
                    "segments": [
                        {"id": "s1", "text": "你好"},
                        {"id": "s2", "text": "世界"}
                    ],
                    "detected_source_language": "en",
                    "warnings": [],
                    "preserve_formatting": true,
                    "usage": {"prompt_tokens": 4}
                })),
            )
        }),
    );
    let addr = spawn(app).await;
    let adapter = TranslationAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = dedicated_fixture(&format!("http://{addr}"));
    let request = ModelRequest::Translation(sample_request(true));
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

    assert_eq!(outcome.usage.character_count, 10);
    match outcome.output {
        ModelOutput::Translation {
            segments,
            detected_source_language,
            warnings,
        } => {
            assert_eq!(segments.len(), 2);
            assert_eq!(segments[0].id, "s1");
            assert_eq!(segments[0].text, "你好");
            assert_eq!(segments[1].id, "s2");
            assert_eq!(detected_source_language.unwrap().as_str(), "en");
            assert!(warnings.is_empty());
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn conflicting_glossary_fails_before_io() {
    let adapter = TranslationAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = dedicated_fixture("http://127.0.0.1:9");
    let mut request = sample_request(false);
    request.glossary.push(GlossaryEntry {
        source: "Hello".into(),
        target: "您好".into(),
    });
    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Translation(request),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
    assert!(err.message().contains("conflicting"));
}

#[tokio::test]
async fn rejects_reordered_or_missing_segment_ids() {
    let app = Router::new().route(
        "/v1/translate",
        post(|| async {
            Json(json!({
                "segments": [
                    {"id": "s2", "text": "世界"},
                    {"id": "s1", "text": "你好"}
                ],
                "preserve_formatting": false
            }))
        }),
    );
    let addr = spawn(app).await;
    let adapter = TranslationAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = dedicated_fixture(&format!("http://{addr}"));
    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Translation(sample_request(false)),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_PROVIDER_RESPONSE");
    assert!(err.message().contains("mismatch"));
}

#[tokio::test]
async fn preserve_formatting_must_survive() {
    let app = Router::new().route(
        "/v1/translate",
        post(|| async {
            Json(json!({
                "segments": [
                    {"id": "s1", "text": "你好"},
                    {"id": "s2", "text": "世界"}
                ],
                "preserve_formatting": false
            }))
        }),
    );
    let addr = spawn(app).await;
    let adapter = TranslationAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = dedicated_fixture(&format!("http://{addr}"));
    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Translation(sample_request(true)),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_PROVIDER_RESPONSE");
    assert!(err.message().contains("preserve_formatting"));
}

#[tokio::test]
async fn chat_bridge_requires_prompt_and_returns_canonical_output() {
    let adapter = TranslationAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = chat_fixture("http://127.0.0.1:9");
    let mut missing_prompt = sample_request(true);
    missing_prompt.prompt = None;
    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Translation(missing_prompt),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_PROMPT_NOT_FOUND");

    let app = Router::new().route(
        "/chat/completions",
        post(|Json(body): Json<Value>| async move {
            assert!(body.get("messages").is_some());
            assert_eq!(body["response_format"]["type"], "json_schema");
            let user = body["messages"][0]["content"].as_str().unwrap();
            assert!(user.contains("glossary"));
            assert!(user.contains("Hello"));
            Json(json!({
                "id": "chatcmpl-tr",
                "choices": [{
                    "finish_reason": "stop",
                    "message": {
                        "role": "assistant",
                        "content": serde_json::to_string(&json!({
                            "segments": [
                                {"id": "s1", "text": "你好"},
                                {"id": "s2", "text": "世界"}
                            ],
                            "detected_source_language": "en",
                            "warnings": [],
                            "preserve_formatting": true
                        })).unwrap()
                    }
                }],
                "usage": {"prompt_tokens": 12, "completion_tokens": 8}
            }))
        }),
    );
    let addr = spawn(app).await;
    let (connection, deployment, credential) = chat_fixture(&format!("http://{addr}"));
    let mut request = sample_request(true);
    request.prompt = Some(PromptRef {
        key: "translation.article.zh_en".into(),
        version: Some("3".into()),
    });
    let outcome = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Translation(request),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap();
    assert_eq!(outcome.provider_request_id.as_deref(), Some("chatcmpl-tr"));
    match outcome.output {
        ModelOutput::Translation { segments, .. } => {
            assert_eq!(segments[0].text, "你好");
            assert_eq!(segments[1].id, "s2");
        }
        other => panic!("unexpected {other:?}"),
    }
}
