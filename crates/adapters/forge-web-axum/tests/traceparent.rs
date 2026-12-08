#![cfg(feature = "otel")]

use axum::body::Body;
use forge_kernel::di::ContainerBuilder;
use forge_web::{HandlerFn, Router};
use forge_web_axum::{build_router, ForgeAxumState};
use http::{Request, StatusCode};
use tower::ServiceExt;

async fn ok() -> forge_web::Json<serde_json::Value> {
    forge_web::Json(serde_json::json!({ "ok": true }))
}

fn request(traceparent: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().uri("/ping").method("GET");
    if let Some(value) = traceparent {
        builder = builder.header("traceparent", value);
    }
    builder.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn incoming_traceparent_is_echoed_as_x_trace_id() {
    let container = ContainerBuilder::new().build().unwrap();
    let state = ForgeAxumState::new(container, Router::new().get("/ping", HandlerFn::new(ok)));

    let trace_id = "4bf92f3577b34da6a3ce929d0e0e4736";
    let response = build_router(state)
        .oneshot(request(Some(&format!("00-{trace_id}-00f067aa0ba902b7-01"))))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("x-trace-id")
            .and_then(|v| v.to_str().ok()),
        Some(trace_id)
    );
}

#[tokio::test]
async fn invalid_traceparent_is_ignored() {
    let container = ContainerBuilder::new().build().unwrap();
    let state = ForgeAxumState::new(container, Router::new().get("/ping", HandlerFn::new(ok)));

    let response = build_router(state)
        .oneshot(request(Some("not-a-traceparent")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get("x-trace-id").is_none());
}
