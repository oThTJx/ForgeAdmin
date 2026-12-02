use forge_kernel::di::ContainerBuilder;
use forge_web::{
    execute_request, HandlerFn, Json, Middleware, MiddlewareFuture, Next, Path, RequestParts,
    Router, WebError, WebResponse,
};
use http::{HeaderMap, Method, StatusCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

async fn ok() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

async fn secret() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "secret": true }))
}

async fn me() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "hit": "me" }))
}

async fn by_id(Path(id): Path<String>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "hit": "id", "id": id }))
}

#[test]
fn nest_prefixes_pattern_and_keeps_route_name() {
    let child = Router::new().named(
        "users.show",
        Method::GET,
        "/{id}",
        HandlerFn::new(by_id),
    );
    let router = Router::new().nest("/users", child);
    let route = &router.routes()[0];
    assert_eq!(route.name.as_deref(), Some("users.show"));
    assert_eq!(route.pattern.as_ref(), "/users/{id}");
}

#[tokio::test]
async fn named_static_route_still_wins_over_param_route() {
    let router = Router::new()
        .named(
            "users.show",
            Method::GET,
            "/users/{id}",
            HandlerFn::new(by_id),
        )
        .named("users.me", Method::GET, "/users/me", HandlerFn::new(me));

    let container = ContainerBuilder::new().build().unwrap();
    let me_resp = execute_request(
        &container,
        &router,
        env_req(&container, "/users/me", HeaderMap::new()),
    )
    .await;
    assert_eq!(me_resp.status, StatusCode::OK);
    let forge_web::ResponseBody::Bytes(bytes) = me_resp.body else {
        panic!("expected body");
    };
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["hit"], "me");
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

struct RequireFlag;

impl Middleware for RequireFlag {
    fn call<'a>(
        &'a self,
        env: &'a mut forge_web::RequestEnv,
        next: Next<'a>,
    ) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            if env.parts.headers.get("x-flag").is_none() {
                return WebResponse::from_error(&WebError::Unauthorized("flag required".into()));
            }
            next.run(env).await
        })
    }
}

fn env_req(
    container: &forge_kernel::di::Container,
    path: &str,
    headers: HeaderMap,
) -> forge_web::RequestEnv {
    let scope = container.create_scope().unwrap();
    forge_web::RequestEnv::new(
        RequestParts {
            method: Method::GET,
            uri: path.parse().unwrap(),
            headers,
            path_params: Default::default(),
        },
        bytes::Bytes::new(),
        container.clone(),
        scope,
    )
}

#[tokio::test]
async fn nest_joins_paths_and_runs_child_middleware_inside_parent() {
    let parent_hits = Arc::new(AtomicUsize::new(0));
    let child_hits = Arc::new(AtomicUsize::new(0));
    let container = ContainerBuilder::new().build().unwrap();

    let protected = Router::new()
        .layer(Arc::new(CountingMiddleware {
            hits: child_hits.clone(),
        }))
        .layer(Arc::new(RequireFlag))
        .get("/secret", HandlerFn::new(secret));

    let router = Router::new()
        .layer(Arc::new(CountingMiddleware {
            hits: parent_hits.clone(),
        }))
        .get("/health", HandlerFn::new(ok))
        .nest("/api", protected);

    let public = execute_request(
        &container,
        &router,
        env_req(&container, "/health", HeaderMap::new()),
    )
    .await;
    assert_eq!(public.status, StatusCode::OK);
    assert_eq!(parent_hits.load(Ordering::SeqCst), 1);
    assert_eq!(child_hits.load(Ordering::SeqCst), 0);

    let denied = execute_request(
        &container,
        &router,
        env_req(&container, "/api/secret", HeaderMap::new()),
    )
    .await;
    assert_eq!(denied.status, StatusCode::UNAUTHORIZED);
    assert_eq!(parent_hits.load(Ordering::SeqCst), 2);
    // Child stack runs (RequireFlag short-circuits after CountingMiddleware).
    assert_eq!(child_hits.load(Ordering::SeqCst), 1);

    let mut headers = HeaderMap::new();
    headers.insert("x-flag", "1".parse().unwrap());
    let allowed = execute_request(
        &container,
        &router,
        env_req(&container, "/api/secret", headers),
    )
    .await;
    assert_eq!(allowed.status, StatusCode::OK);
    assert_eq!(parent_hits.load(Ordering::SeqCst), 3);
    assert_eq!(child_hits.load(Ordering::SeqCst), 2);
}
