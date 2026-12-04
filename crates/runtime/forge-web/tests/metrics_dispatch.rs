use forge_kernel::di::ContainerBuilder;
use forge_web::{execute_request, HandlerFn, Json, Metrics, RequestParts, Router};
use http::{HeaderMap, Method, StatusCode};
use std::sync::Arc;

async fn ok() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

fn env(
    container: &forge_kernel::di::Container,
    method: Method,
    path: &str,
) -> forge_web::RequestEnv {
    let scope = container.create_scope().unwrap();
    forge_web::RequestEnv::new(
        RequestParts {
            method,
            uri: path.parse().unwrap(),
            headers: HeaderMap::new(),
            path_params: Default::default(),
            peer: None,
        },
        bytes::Bytes::new(),
        container.clone(),
        scope,
    )
}

#[tokio::test]
async fn dispatch_records_route_status_including_404() {
    let container = ContainerBuilder::new().build().unwrap();
    let metrics = Arc::new(Metrics::new());
    let router = Router::new()
        .get("/items/{id}", HandlerFn::new(ok))
        .with_metrics(metrics.clone());

    let response = execute_request(
        &container,
        &router,
        env(&container, Method::GET, "/items/42"),
    )
    .await;
    assert_eq!(response.status, StatusCode::OK);

    let missing = execute_request(&container, &router, env(&container, Method::GET, "/nope")).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    let text = metrics.render();
    // Route template, not the concrete id (cardinality control).
    assert!(text.contains(r#"route="/items/{id}""#), "{text}");
    assert!(text.contains("status=\"200\""), "{text}");
    assert!(text.contains(r#"route="(unmatched)""#), "{text}");
    assert!(text.contains("status=\"404\""), "{text}");
    assert!(text.contains("forge_http_requests_in_flight 0"), "{text}");
}
