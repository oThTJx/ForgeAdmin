//! Static route segments must beat `{param}` segments regardless of registration order.

use forge_web::{request_env, HandlerFn, Json, Method, Path, RequestParts, Router};
use forge_web_axum::execute_request;
use http::Uri;

async fn me() -> Json<serde_json::Value> {
    Json(serde_json::json!({"hit": "me"}))
}

async fn by_id(Path(id): Path<String>) -> Json<serde_json::Value> {
    Json(serde_json::json!({"hit": "id", "id": id}))
}

async fn body_json(router: &Router, path: &str) -> serde_json::Value {
    let container = forge_kernel::di::ContainerBuilder::new().build().unwrap();
    let parts = RequestParts {
        method: Method::GET,
        uri: path.parse::<Uri>().unwrap(),
        headers: Default::default(),
        path_params: Default::default(),
        peer: None,
    };
    let env = request_env(container.clone(), parts, bytes::Bytes::new()).unwrap();
    let resp = execute_request(&container, router, env).await;
    let bytes = match resp.body {
        forge_web::ResponseBody::Bytes(b) => b,
        _ => panic!("expected json body"),
    };
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn static_route_wins_over_param_route() {
    // Param route registered first on purpose.
    let router = Router::new()
        .get("/users/{id}", HandlerFn::new(by_id))
        .get("/users/me", HandlerFn::new(me));

    let hit = body_json(&router, "/users/me").await;
    assert_eq!(hit["hit"], "me", "static route must win: {hit}");

    let param = body_json(&router, "/users/42").await;
    assert_eq!(param["hit"], "id");
    assert_eq!(param["id"], "42");
}
