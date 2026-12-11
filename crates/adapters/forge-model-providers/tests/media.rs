use std::net::SocketAddr;

use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use forge_model::{
    AdapterCall, AdapterCallMeta, ConformanceState, CredentialLease, EndpointBinding, HttpMethod,
    ModelDeployment, OperationCapabilities, ParameterOverrides, ProviderAdapter,
    ProviderConnection,
};
use forge_model_providers::{GuardedHttpClient, OpenAiMediaAdapter};
use forge_module_ai_api::{
    AdapterId, BillingScheme, ImageRequest, MediaJobStatus, MediaRef, ModelOutput, ModelRequest,
    OperationKind, RouteKey, SpeechToTextRequest, TextToSpeechRequest, VideoRequest,
};
use forge_secret::SecretString;
use serde_json::{json, Value};
use tokio::net::TcpListener;

fn media_fixture(
    base: &str,
    path: &str,
    op: OperationKind,
    conformance: ConformanceState,
) -> (ProviderConnection, ModelDeployment, CredentialLease) {
    let connection = ProviderConnection {
        id: "openai".into(),
        preset_id: Some("openai".into()),
        display_name: "OpenAI".into(),
        base_url: base.into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: format!("{op:?}").to_ascii_lowercase(),
        alias: "media".into(),
        connection_id: "openai".into(),
        upstream_model: "media-model".into(),
        operation: op,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("openai_media"),
            endpoint_path: path.into(),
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
        conformance,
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
async fn image_generation_and_edit_normalize_assets() {
    let app = Router::new().route(
        "/images/generations",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["prompt"], "a cat");
            assert_eq!(body["image"], "https://example.com/src.png");
            assert_eq!(body["size"], "1024x1024");
            (
                StatusCode::OK,
                Json(json!({
                    "data": [
                        {"url": "https://cdn.example.com/out.png"},
                        {"b64_json": "aaaa"}
                    ]
                })),
            )
        }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiMediaAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = media_fixture(
        &format!("http://{addr}"),
        "/images/generations",
        OperationKind::ImageGeneration,
        ConformanceState::Passed,
    );
    let request = ModelRequest::Image(ImageRequest {
        prompt: "a cat".into(),
        negative_prompt: None,
        size: Some("1024x1024".into()),
        n: Some(2),
        source_image: Some(MediaRef {
            uri: "https://example.com/src.png".into(),
            mime_type: Some("image/png".into()),
            sha256: None,
            expires_at_unix_ms: None,
        }),
        provider_options: Value::Null,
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
    assert_eq!(outcome.usage.image_count, 2);
    assert_eq!(deployment.conformance, ConformanceState::Passed);
    match outcome.output {
        ModelOutput::Media { assets } => {
            assert_eq!(assets[0].uri, "https://cdn.example.com/out.png");
            assert!(assets[1].uri.starts_with("data:image/png;base64,"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn speech_and_tts_record_usage() {
    let app = Router::new()
        .route(
            "/audio/transcriptions",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["file"]["url"], "https://example.com/a.wav");
                Json(json!({"text": "hello", "duration": 1.5}))
            }),
        )
        .route(
            "/audio/speech",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["input"], "hi");
                assert_eq!(body["voice"], "alloy");
                Json(json!({"url": "https://cdn.example.com/a.mp3", "duration": 0.8}))
            }),
        );
    let addr = spawn(app).await;
    let adapter = OpenAiMediaAdapter::new(GuardedHttpClient::with_test_policy().unwrap());

    let (connection, deployment, credential) = media_fixture(
        &format!("http://{addr}"),
        "/audio/transcriptions",
        OperationKind::SpeechToText,
        ConformanceState::Passed,
    );
    let stt = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::SpeechToText(SpeechToTextRequest {
                audio: MediaRef {
                    uri: "https://example.com/a.wav".into(),
                    mime_type: Some("audio/wav".into()),
                    sha256: None,
                    expires_at_unix_ms: None,
                },
                language: None,
                provider_options: Value::Null,
            }),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap();
    assert_eq!(stt.usage.audio_seconds, 1.5);
    match stt.output {
        ModelOutput::Text { text } => assert_eq!(text, "hello"),
        other => panic!("unexpected {other:?}"),
    }

    let (connection, deployment, credential) = media_fixture(
        &format!("http://{addr}"),
        "/audio/speech",
        OperationKind::TextToSpeech,
        ConformanceState::Passed,
    );
    let tts = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::TextToSpeech(TextToSpeechRequest {
                text: "hi".into(),
                voice: Some("alloy".into()),
                format: None,
                provider_options: Value::Null,
            }),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap();
    assert_eq!(tts.usage.character_count, 2);
    assert_eq!(tts.usage.audio_seconds, 0.8);
}

#[tokio::test]
async fn video_accepted_poll_completed_and_cancel() {
    let app = Router::new().route(
        "/videos",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["prompt"], "wave");
            Json(json!({"id": "vid_1"}))
        }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiMediaAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = media_fixture(
        &format!("http://{addr}"),
        "/videos",
        OperationKind::VideoGeneration,
        ConformanceState::ContractFirst,
    );
    assert_eq!(deployment.conformance, ConformanceState::ContractFirst);

    let route = RouteKey::parse("media.video.demo").unwrap();
    let request = ModelRequest::Video(VideoRequest {
        prompt: "wave".into(),
        duration_seconds: Some(4),
        size: None,
        provider_options: Value::Null,
    });
    let accepted = adapter
        .start_media(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: AdapterCallMeta {
                invocation_id: Some("inv-1"),
                tenant_id: Some("t1"),
                route: Some(&route),
                idempotency_key: Some("idem-1"),
            },
        })
        .await
        .unwrap();
    assert_eq!(accepted.status, MediaJobStatus::Accepted);
    assert_eq!(accepted.handle.job_id, "vid_1");

    let running = adapter.poll_media(&accepted.handle).await.unwrap();
    assert_eq!(running.status, MediaJobStatus::Running);
    let completed = adapter.poll_media(&accepted.handle).await.unwrap();
    assert_eq!(completed.status, MediaJobStatus::Completed);
    assert!(matches!(completed.output, Some(ModelOutput::Media { .. })));

    // Idempotency retains the same job.
    let again = adapter
        .start_media(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: AdapterCallMeta {
                invocation_id: Some("inv-2"),
                tenant_id: Some("t1"),
                route: Some(&route),
                idempotency_key: Some("idem-1"),
            },
        })
        .await
        .unwrap();
    assert_eq!(again.handle.job_id, "vid_1");

    let cancelled = adapter.cancel_media(&accepted.handle).await.unwrap();
    assert_eq!(cancelled.status, MediaJobStatus::Cancelled);
}

#[tokio::test]
async fn poll_rejects_foreign_tenant_or_route() {
    let app = Router::new().route("/videos", post(|| async { Json(json!({"id": "vid_x"})) }));
    let addr = spawn(app).await;
    let adapter = OpenAiMediaAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = media_fixture(
        &format!("http://{addr}"),
        "/videos",
        OperationKind::VideoGeneration,
        ConformanceState::ContractFirst,
    );
    let route = RouteKey::parse("media.video.demo").unwrap();
    let request = ModelRequest::Video(VideoRequest {
        prompt: "x".into(),
        duration_seconds: None,
        size: None,
        provider_options: Value::Null,
    });
    let accepted = adapter
        .start_media(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &request,
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: AdapterCallMeta {
                invocation_id: Some("inv-1"),
                tenant_id: Some("t1"),
                route: Some(&route),
                idempotency_key: None,
            },
        })
        .await
        .unwrap();

    let mut foreign = accepted.handle.clone();
    foreign.tenant_id = Some("t2".into());
    let err = adapter.poll_media(&foreign).await.unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");

    let other_route = RouteKey::parse("media.video.other").unwrap();
    let mut foreign_route = accepted.handle.clone();
    foreign_route.route = other_route;
    let err = adapter.poll_media(&foreign_route).await.unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
}
