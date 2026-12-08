//! End-to-end: query percent-decoding preserves CJK through forge-web extractors.

use forge_kernel::di::ContainerBuilder;
use forge_web::{request_env, HandlerFn, Json, Query, RequestParts, Router, WebError};
use forge_web_axum::execute_request;
use http::{Method, StatusCode, Uri};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
struct Search {
    q: String,
}

#[tokio::test]
async fn query_echoes_cjk_percent_encoded_value() {
    let router = Router::new().get(
        "/search",
        HandlerFn::new(|Query(s): Query<Search>| async move {
            Ok::<_, WebError>(Json(json!({ "q": s.q })))
        }),
    );

    let container = ContainerBuilder::new().build().expect("empty di");
    let parts = RequestParts {
        method: Method::GET,
        uri: Uri::from_static("/search?q=%E8%AE%A2%E5%8D%95"),
        headers: Default::default(),
        path_params: Default::default(),
        peer: None,
    };
    let env = request_env(container.clone(), parts, bytes::Bytes::new()).expect("env");
    let resp = execute_request(&container, &router, env).await;
    assert_eq!(resp.status, StatusCode::OK);
    let body = match resp.body {
        forge_web::ResponseBody::Bytes(b) => String::from_utf8(b.to_vec()).expect("utf8"),
        other => panic!("unexpected body: {other:?}"),
    };
    assert!(body.contains("订单"), "body={body}");
}
