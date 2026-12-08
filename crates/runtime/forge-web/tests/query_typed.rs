//! Query<T> must parse typed values and percent-decode, not string-only maps.

use forge_web::{request_env, HandlerFn, Json, Method, Query, RequestParts, Router};
use forge_web_axum::execute_request;
use http::Uri;
use serde::Deserialize;

#[derive(Deserialize)]
struct Params {
    page: u32,
    active: bool,
    name: String,
}

async fn echo(Query(p): Query<Params>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "page": p.page,
        "active": p.active,
        "name": p.name,
    }))
}

#[tokio::test]
async fn typed_query_values_are_parsed_and_decoded() {
    let container = forge_kernel::di::ContainerBuilder::new().build().unwrap();
    let router = Router::new().get("/items", HandlerFn::new(echo));
    let parts = RequestParts {
        method: Method::GET,
        uri: "/items?page=2&active=true&name=hello%20world"
            .parse::<Uri>()
            .unwrap(),
        headers: Default::default(),
        path_params: Default::default(),
        peer: None,
    };
    let env = request_env(container.clone(), parts, bytes::Bytes::new()).unwrap();
    let resp = execute_request(&container, &router, env).await;

    assert_eq!(resp.status, http::StatusCode::OK);
    let body = match resp.body {
        forge_web::ResponseBody::Bytes(b) => b,
        _ => panic!("expected json body"),
    };
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["page"], 2);
    assert_eq!(v["active"], true);
    assert_eq!(v["name"], "hello world");
}
