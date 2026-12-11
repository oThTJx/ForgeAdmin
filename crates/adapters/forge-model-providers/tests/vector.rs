use std::net::SocketAddr;

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use forge_model::{
    AdapterCall, ConformanceState, CredentialLease, EndpointBinding, HttpMethod, ModelDeployment,
    OperationCapabilities, ParameterOverrides, ProviderAdapter, ProviderConnection,
};
use forge_model_providers::{GuardedHttpClient, OpenAiEmbeddingAdapter, OpenAiStyleRerankAdapter};
use forge_module_ai_api::{
    AdapterId, BillingScheme, EmbeddingRequest, ModelOutput, ModelRequest, OperationKind,
    RerankRequest,
};
use forge_secret::SecretString;
use serde_json::{json, Value};
use tokio::net::TcpListener;

fn embedding_fixture(base: &str) -> (ProviderConnection, ModelDeployment, CredentialLease) {
    let connection = ProviderConnection {
        id: "openai".into(),
        preset_id: Some("openai".into()),
        display_name: "OpenAI".into(),
        base_url: base.into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: "emb".into(),
        alias: "emb".into(),
        connection_id: "openai".into(),
        upstream_model: "text-embedding-3-small".into(),
        operation: OperationKind::Embedding,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("openai_embeddings"),
            endpoint_path: "/embeddings".into(),
            method: HttpMethod::Post,
            stream_path: None,
        },
        capabilities: OperationCapabilities {
            embedding_dimensions: Some(3),
            ..OperationCapabilities::default()
        },
        billing: BillingScheme::Tokens {
            input_per_million: 1.0,
            output_per_million: 0.0,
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

fn rerank_fixture(base: &str) -> (ProviderConnection, ModelDeployment, CredentialLease) {
    let connection = ProviderConnection {
        id: "openai".into(),
        preset_id: Some("openai".into()),
        display_name: "OpenAI".into(),
        base_url: base.into(),
        enabled: true,
    };
    let deployment = ModelDeployment {
        id: "rerank".into(),
        alias: "rerank".into(),
        connection_id: "openai".into(),
        upstream_model: "rerank-v1".into(),
        operation: OperationKind::Rerank,
        enabled: true,
        endpoint: EndpointBinding {
            adapter_id: AdapterId::new("openai_rerank"),
            endpoint_path: "/rerank".into(),
            method: HttpMethod::Post,
            stream_path: None,
        },
        capabilities: OperationCapabilities {
            rerank_max_docs: Some(8),
            ..OperationCapabilities::default()
        },
        billing: BillingScheme::Tokens {
            input_per_million: 1.0,
            output_per_million: 0.0,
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
async fn embedding_preserves_batch_order_dimensions_and_usage() {
    let app = Router::new().route(
        "/embeddings",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["model"], "text-embedding-3-small");
            assert_eq!(body["input"], json!(["b", "a"]));
            assert_eq!(body["dimensions"], 3);
            let mut headers = HeaderMap::new();
            headers.insert(
                "x-ratelimit-remaining-requests",
                HeaderValue::from_static("9"),
            );
            (
                StatusCode::OK,
                headers,
                // Return reversed indexes to prove reordering.
                Json(json!({
                    "data": [
                        {"index": 1, "embedding": [0.1, 0.2, 0.3]},
                        {"index": 0, "embedding": [0.4, 0.5, 0.6]}
                    ],
                    "usage": {"prompt_tokens": 4, "total_tokens": 4}
                })),
            )
        }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiEmbeddingAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = embedding_fixture(&format!("http://{addr}"));
    let request = ModelRequest::Embedding(EmbeddingRequest {
        texts: vec!["b".into(), "a".into()],
        dimensions: Some(3),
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

    assert_eq!(outcome.usage.input_tokens, 4);
    assert_eq!(outcome.usage.embedding_count, 2);
    assert_eq!(outcome.feedback.remaining_requests, Some(9));
    match outcome.output {
        ModelOutput::Embedding {
            vectors,
            dimensions,
        } => {
            assert_eq!(dimensions, 3);
            assert_eq!(vectors.len(), 2);
            assert_eq!(vectors[0], vec![0.4, 0.5, 0.6]);
            assert_eq!(vectors[1], vec![0.1, 0.2, 0.3]);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn embedding_rejects_vector_length_mismatch() {
    let app = Router::new().route(
        "/embeddings",
        post(|| async {
            Json(json!({
                "data": [
                    {"index": 0, "embedding": [0.1, 0.2]},
                    {"index": 1, "embedding": [0.1, 0.2, 0.3]}
                ],
                "usage": {"prompt_tokens": 1}
            }))
        }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiEmbeddingAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = embedding_fixture(&format!("http://{addr}"));
    let request = ModelRequest::Embedding(EmbeddingRequest::texts(vec!["a".into(), "b".into()]));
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
    assert_eq!(err.code(), "AI_INVALID_PROVIDER_RESPONSE");
    assert!(err.message().contains("length mismatch"));
}

#[tokio::test]
async fn embedding_rejects_count_mismatch() {
    let app = Router::new().route(
        "/embeddings",
        post(|| async {
            Json(json!({
                "data": [{"index": 0, "embedding": [0.1, 0.2, 0.3]}],
                "usage": {"prompt_tokens": 1}
            }))
        }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiEmbeddingAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = embedding_fixture(&format!("http://{addr}"));
    let request = ModelRequest::Embedding(EmbeddingRequest::texts(vec!["a".into(), "b".into()]));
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
    assert_eq!(err.code(), "AI_INVALID_PROVIDER_RESPONSE");
}

#[tokio::test]
async fn rerank_maps_scores_top_n_and_document_count() {
    let app = Router::new().route(
        "/rerank",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["model"], "rerank-v1");
            assert_eq!(body["query"], "forge");
            assert_eq!(body["documents"], json!(["a", "b", "c"]));
            assert_eq!(body["top_n"], 2);
            let mut headers = HeaderMap::new();
            headers.insert(
                "x-ratelimit-remaining-tokens",
                HeaderValue::from_static("100"),
            );
            (
                StatusCode::OK,
                headers,
                Json(json!({
                    "results": [
                        {"index": 2, "relevance_score": 0.9, "document": "c"},
                        {"index": 0, "relevance_score": 0.5}
                    ],
                    "usage": {"prompt_tokens": 6}
                })),
            )
        }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiStyleRerankAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = rerank_fixture(&format!("http://{addr}"));
    let request = ModelRequest::Rerank(RerankRequest {
        query: "forge".into(),
        documents: vec!["a".into(), "b".into(), "c".into()],
        top_n: Some(2),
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

    assert_eq!(outcome.usage.input_tokens, 6);
    assert_eq!(outcome.usage.document_count, 3);
    assert_eq!(outcome.feedback.remaining_tokens, Some(100));
    match outcome.output {
        ModelOutput::Rerank { rankings } => {
            assert_eq!(rankings.len(), 2);
            assert_eq!(rankings[0].index, 2);
            assert_eq!(rankings[0].score, 0.9);
            assert_eq!(rankings[0].document.as_deref(), Some("c"));
            assert_eq!(rankings[1].index, 0);
            assert_eq!(rankings[1].document.as_deref(), Some("a"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn rerank_validates_top_n_and_max_docs() {
    let adapter = OpenAiStyleRerankAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = rerank_fixture("http://127.0.0.1:9");

    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Rerank(RerankRequest {
                query: "q".into(),
                documents: vec!["a".into()],
                top_n: Some(0),
                provider_options: Value::Null,
            }),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");

    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Rerank(RerankRequest {
                query: "q".into(),
                documents: vec!["a".into()],
                top_n: Some(2),
                provider_options: Value::Null,
            }),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");

    let many: Vec<String> = (0..9).map(|i| format!("d{i}")).collect();
    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Rerank(RerankRequest {
                query: "q".into(),
                documents: many,
                top_n: None,
                provider_options: Value::Null,
            }),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
    assert!(err.message().contains("limit"));
}

#[tokio::test]
async fn rerank_rejects_malformed_results() {
    let app = Router::new().route(
        "/rerank",
        post(|| async { Json(json!({"results": [{"relevance_score": 1.0}]})) }),
    );
    let addr = spawn(app).await;
    let adapter = OpenAiStyleRerankAdapter::new(GuardedHttpClient::with_test_policy().unwrap());
    let (connection, deployment, credential) = rerank_fixture(&format!("http://{addr}"));
    let err = adapter
        .invoke(AdapterCall {
            connection: &connection,
            deployment: &deployment,
            endpoint: &deployment.endpoint,
            credential: &credential,
            request: &ModelRequest::Rerank(RerankRequest {
                query: "q".into(),
                documents: vec!["a".into()],
                top_n: None,
                provider_options: Value::Null,
            }),
            deadline: None,
            params: &forge_model::EMPTY_PARAMETER_OVERRIDES,
            meta: Default::default(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_PROVIDER_RESPONSE");
}
