use forge_kernel::di::ContainerBuilder;
use forge_web::{
    execute_request, AccessLogMiddleware, AccessLogRecord, AccessLogSink, CorsMiddleware,
    HandlerFn, Json, Middleware, MiddlewareFuture, Next, RateLimitMiddleware, RequestId,
    RequestIdMiddleware, RequestParts, Router, SecurityHeadersMiddleware, TimeoutMiddleware,
    WebError, WebResponse,
};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

async fn ok() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

struct CountingMiddleware {
    hits: Arc<AtomicUsize>,
}

impl Middleware for CountingMiddleware {
    fn call<'a>(
        &'a self,
        env: &'a mut forge_web::RequestEnv,
        next: Next<'a>,
    ) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            self.hits.fetch_add(1, Ordering::SeqCst);
            next.run(env).await
        })
    }
}

struct BlockMiddleware;

impl Middleware for BlockMiddleware {
    fn call<'a>(
        &'a self,
        _env: &'a mut forge_web::RequestEnv,
        _next: Next<'a>,
    ) -> MiddlewareFuture<'a> {
        Box::pin(async move { WebResponse::from_error(&WebError::Forbidden("blocked".into())) })
    }
}

fn env_req(
    container: &forge_kernel::di::Container,
    method: Method,
    path: &str,
    headers: HeaderMap,
) -> forge_web::RequestEnv {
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

fn env_get(container: &forge_kernel::di::Container, path: &str) -> forge_web::RequestEnv {
    env_req(container, Method::GET, path, HeaderMap::new())
}

#[tokio::test]
async fn middleware_runs_before_handler_and_sets_request_id() {
    let hits = Arc::new(AtomicUsize::new(0));
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .layer(Arc::new(CountingMiddleware { hits: hits.clone() }))
        .layer(Arc::new(RequestIdMiddleware::new()))
        .get("/ok", HandlerFn::new(ok));

    let response = execute_request(&container, &router, env_get(&container, "/ok")).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(response.headers.get("x-request-id").is_some());
}

#[tokio::test]
async fn middleware_can_short_circuit() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .layer(Arc::new(BlockMiddleware))
        .get("/ok", HandlerFn::new(ok));

    let response = execute_request(&container, &router, env_get(&container, "/ok")).await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
}

#[test]
fn request_id_extension_roundtrip() {
    let mut ext = forge_web::Extensions::new();
    ext.insert(RequestId("abc".into()));
    assert_eq!(ext.get::<RequestId>().unwrap().0, "abc");
}

#[test]
#[should_panic(expected = "wildcard Access-Control-Allow-Origin is forbidden")]
fn cors_rejects_wildcard_origin() {
    let _ = CorsMiddleware::new().allow_origin("*");
}

#[tokio::test]
async fn cors_sets_headers_and_handles_preflight() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .layer(Arc::new(
            CorsMiddleware::new().allow_origin("https://app.example"),
        ))
        .get("/ok", HandlerFn::new(ok));

    let get = execute_request(&container, &router, env_get(&container, "/ok")).await;
    assert_eq!(get.status, StatusCode::OK);
    assert_eq!(
        get.headers
            .get(http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok()),
        Some("https://app.example")
    );

    let preflight = execute_request(
        &container,
        &router,
        env_req(&container, Method::OPTIONS, "/ok", HeaderMap::new()),
    )
    .await;
    assert_eq!(preflight.status, StatusCode::NO_CONTENT);
    assert!(preflight
        .headers
        .get(http::header::ACCESS_CONTROL_ALLOW_METHODS)
        .is_some());
}

#[tokio::test]
async fn rate_limit_rejects_after_budget() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .layer(Arc::new(RateLimitMiddleware::new(
            2,
            Duration::from_secs(60),
        )))
        .get("/ok", HandlerFn::new(ok));

    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.10"));

    for _ in 0..2 {
        let response = execute_request(
            &container,
            &router,
            env_req(&container, Method::GET, "/ok", headers.clone()),
        )
        .await;
        assert_eq!(response.status, StatusCode::OK);
    }

    let blocked = execute_request(
        &container,
        &router,
        env_req(&container, Method::GET, "/ok", headers),
    )
    .await;
    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
}

#[derive(Default)]
struct MemAccessLog {
    records: Mutex<Vec<AccessLogRecord>>,
}

impl AccessLogSink for MemAccessLog {
    fn log(&self, record: AccessLogRecord) {
        self.records.lock().expect("poison").push(record);
    }
}

#[tokio::test]
async fn security_headers_are_applied() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .layer(Arc::new(
            SecurityHeadersMiddleware::new()
                .content_security_policy("default-src 'none'")
                .permissions_policy("geolocation=()"),
        ))
        .get("/ok", HandlerFn::new(ok));

    let response = execute_request(&container, &router, env_get(&container, "/ok")).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response
            .headers
            .get("x-frame-options")
            .and_then(|v| v.to_str().ok()),
        Some("DENY")
    );
    assert_eq!(
        response
            .headers
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        response
            .headers
            .get("referrer-policy")
            .and_then(|v| v.to_str().ok()),
        Some("no-referrer")
    );
    assert_eq!(
        response
            .headers
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some("default-src 'none'")
    );
    assert_eq!(
        response
            .headers
            .get("permissions-policy")
            .and_then(|v| v.to_str().ok()),
        Some("geolocation=()")
    );
}

#[tokio::test]
async fn timeout_middleware_returns_504() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .layer(Arc::new(TimeoutMiddleware::new(Duration::from_millis(30))))
        .get(
            "/slow",
            HandlerFn::new(|| async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Json(serde_json::json!({ "ok": true }))
            }),
        );

    let response = execute_request(&container, &router, env_get(&container, "/slow")).await;
    assert_eq!(response.status, StatusCode::GATEWAY_TIMEOUT);
}

#[tokio::test]
async fn access_log_records_status_and_request_id() {
    let sink = Arc::new(MemAccessLog::default());
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .layer(Arc::new(RequestIdMiddleware::new()))
        .layer(Arc::new(AccessLogMiddleware::new(sink.clone())))
        .get("/ok", HandlerFn::new(ok));

    let response = execute_request(&container, &router, env_get(&container, "/ok")).await;
    assert_eq!(response.status, StatusCode::OK);

    let records = sink.records.lock().expect("poison");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].status, StatusCode::OK);
    assert_eq!(records[0].path, "/ok");
    assert_eq!(records[0].method, Method::GET);
    assert!(records[0].request_id.is_some());
}
