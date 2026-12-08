//! End-to-end: query percent-decoding preserves CJK through Axum extractors.

use axum::extract::Query;
use axum::routing::get;
use axum::{Json, Router};
use http::{Request, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use tower::ServiceExt;

#[derive(Debug, Deserialize)]
struct Search {
    q: String,
}

#[tokio::test]
async fn query_echoes_cjk_percent_encoded_value() {
    let app = Router::new().route(
        "/search",
        get(|Query(s): Query<Search>| async move { Json(json!({ "q": s.q })) }),
    );

    let req = Request::builder()
        .method("GET")
        .uri("/search?q=%E8%AE%A2%E5%8D%95")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("body");
    let body: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(body["q"], "订单");
}
