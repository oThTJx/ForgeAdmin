use forge_kernel::di::ContainerBuilder;
use forge_web::{
    execute_request, Claim, HandlerFn, IdempotencyMiddleware, IdempotencyStore,
    MemoryIdempotencyStore, RequestParts, ResponseBody, Router, WebError,
};
use http::{HeaderMap, Method, StatusCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn env(
    container: &forge_kernel::di::Container,
    method: Method,
    path: &str,
    key: Option<&str>,
) -> forge_web::RequestEnv {
    let mut headers = HeaderMap::new();
    if let Some(key) = key {
        headers.insert("idempotency-key", key.parse().unwrap());
    }
    let scope = container.create_scope().unwrap();
    forge_web::RequestEnv::new(
        RequestParts {
            method,
            uri: path.parse().unwrap(),
            headers,
            path_params: Default::default(),
            peer: None,
        },
        bytes::Bytes::new(),
        container.clone(),
        scope,
    )
}

fn body_of(response: &forge_web::WebResponse) -> Vec<u8> {
    match &response.body {
        ResponseBody::Bytes(b) => b.to_vec(),
        ResponseBody::Empty => Vec::new(),
        ResponseBody::Stream(_) | ResponseBody::Upgrade(_) => {
            panic!("idempotency tests expect replayable bodies")
        }
    }
}

#[tokio::test]
async fn replays_completed_response_for_same_key() {
    let counter = Arc::new(AtomicUsize::new(0));
    let calls = counter.clone();
    let router = Router::new()
        .layer(Arc::new(IdempotencyMiddleware::new(Arc::new(
            MemoryIdempotencyStore::new(),
        ))))
        .post(
            "/do",
            HandlerFn::new(move || {
                let calls = calls.clone();
                async move {
                    let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    forge_web::Json(serde_json::json!({ "n": n }))
                }
            }),
        );
    let container = ContainerBuilder::new().build().unwrap();
    let key = "8b3c0d2e-1234-4abc-9def-0123456789ab";

    let first = execute_request(
        &container,
        &router,
        env(&container, Method::POST, "/do", Some(key)),
    )
    .await;
    let second = execute_request(
        &container,
        &router,
        env(&container, Method::POST, "/do", Some(key)),
    )
    .await;

    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(second.status, StatusCode::OK);
    assert_eq!(body_of(&first), body_of(&second));
    assert_eq!(
        second
            .headers
            .get("idempotency-replayed")
            .and_then(|v| v.to_str().ok()),
        Some("true")
    );
    assert!(first.headers.get("idempotency-replayed").is_none());
    assert_eq!(counter.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn without_key_every_request_executes() {
    let counter = Arc::new(AtomicUsize::new(0));
    let calls = counter.clone();
    let router = Router::new()
        .layer(Arc::new(IdempotencyMiddleware::new(Arc::new(
            MemoryIdempotencyStore::new(),
        ))))
        .post(
            "/do",
            HandlerFn::new(move || {
                let calls = calls.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    forge_web::Json(serde_json::json!({ "ok": true }))
                }
            }),
        );
    let container = ContainerBuilder::new().build().unwrap();
    for _ in 0..2 {
        let _ = execute_request(
            &container,
            &router,
            env(&container, Method::POST, "/do", None),
        )
        .await;
    }
    assert_eq!(counter.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn server_errors_release_the_key() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let calls = attempts.clone();
    let router = Router::new()
        .layer(Arc::new(IdempotencyMiddleware::new(Arc::new(
            MemoryIdempotencyStore::new(),
        ))))
        .post(
            "/flaky",
            HandlerFn::new(move || {
                let calls = calls.clone();
                async move {
                    let n = calls.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        Err::<forge_web::Json<serde_json::Value>, _>(WebError::Internal(
                            "boom".into(),
                        ))
                    } else {
                        Ok(forge_web::Json(serde_json::json!({ "retried": true })))
                    }
                }
            }),
        );
    let container = ContainerBuilder::new().build().unwrap();
    let key = "11111111-2222-4333-8444-555555555555";

    let first = execute_request(
        &container,
        &router,
        env(&container, Method::POST, "/flaky", Some(key)),
    )
    .await;
    assert_eq!(first.status, StatusCode::INTERNAL_SERVER_ERROR);

    let second = execute_request(
        &container,
        &router,
        env(&container, Method::POST, "/flaky", Some(key)),
    )
    .await;
    assert_eq!(second.status, StatusCode::OK);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn invalid_key_is_rejected_and_busy_key_conflicts() {
    let store = Arc::new(MemoryIdempotencyStore::new());
    let router = Router::new()
        .layer(Arc::new(IdempotencyMiddleware::new(store.clone())))
        .post(
            "/do",
            HandlerFn::new(|| async { forge_web::Json(serde_json::json!({ "ok": true })) }),
        );
    let container = ContainerBuilder::new().build().unwrap();

    let bad = execute_request(
        &container,
        &router,
        env(&container, Method::POST, "/do", Some("short")),
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);

    let key = "99999999-8888-4777-8666-555555555555";
    assert!(matches!(
        store.claim(&format!("POST:/do:{key}")).await.unwrap(),
        Claim::Execute
    ));
    let busy = execute_request(
        &container,
        &router,
        env(&container, Method::POST, "/do", Some(key)),
    )
    .await;
    assert_eq!(busy.status, StatusCode::CONFLICT);
}
