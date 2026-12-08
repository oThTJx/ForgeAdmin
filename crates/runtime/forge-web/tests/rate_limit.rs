//! Rate limiter must return 429 with a Retry-After hint.

use forge_web::{request_env, HandlerFn, Json, Method, RateLimitMiddleware, RequestParts, Router};
use forge_web_axum::execute_request;
use http::Uri;
use std::sync::Arc;
use std::time::Duration;

fn request_parts() -> RequestParts {
    let mut headers = http::HeaderMap::new();
    headers.insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
    RequestParts {
        method: Method::GET,
        uri: "/r".parse::<Uri>().unwrap(),
        headers,
        path_params: Default::default(),
        peer: None,
    }
}

#[tokio::test]
async fn returns_429_with_retry_after() {
    let container = forge_kernel::di::ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .layer(Arc::new(RateLimitMiddleware::new(
            2,
            Duration::from_secs(60),
        )))
        .get(
            "/r",
            HandlerFn::new(|| async { Json(serde_json::json!({"ok": true})) }),
        );

    for _ in 0..2 {
        let env = request_env(container.clone(), request_parts(), bytes::Bytes::new()).unwrap();
        let resp = execute_request(&container, &router, env).await;
        assert_eq!(resp.status, http::StatusCode::OK);
    }

    let env = request_env(container.clone(), request_parts(), bytes::Bytes::new()).unwrap();
    let resp = execute_request(&container, &router, env).await;
    assert_eq!(resp.status, http::StatusCode::TOO_MANY_REQUESTS);

    let retry = resp
        .headers
        .get(http::header::RETRY_AFTER)
        .expect("Retry-After header");
    let secs: u64 = retry.to_str().unwrap().parse().unwrap();
    assert!(secs >= 1, "retry-after must be a positive seconds value");
}
