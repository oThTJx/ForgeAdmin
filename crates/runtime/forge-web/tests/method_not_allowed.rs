use forge_kernel::di::ContainerBuilder;
use forge_web::{execute_request, HandlerFn, Json, RequestParts, Router, WebError};
use http::{HeaderMap, Method, StatusCode};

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
async fn wrong_method_returns_405_with_allow() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .get("/items", HandlerFn::new(ok))
        .post("/items", HandlerFn::new(ok))
        .delete("/items", HandlerFn::new(ok));

    let response =
        execute_request(&container, &router, env(&container, Method::PUT, "/items")).await;
    assert_eq!(response.status, StatusCode::METHOD_NOT_ALLOWED);
    let allow = response
        .headers
        .get(http::header::ALLOW)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(allow.contains("GET"));
    assert!(allow.contains("POST"));
    assert!(allow.contains("DELETE"));
    assert!(!allow.contains("PUT"));

    let body = match &response.body {
        forge_web::ResponseBody::Bytes(b) => {
            serde_json::from_slice::<serde_json::Value>(b).unwrap()
        }
        _ => panic!("expected json body"),
    };
    assert_eq!(body["code"], "method_not_allowed");
    assert_eq!(WebError::MethodNotAllowed.code(), "method_not_allowed");
    assert_eq!(WebError::InvalidCredentials.code(), "invalid_credentials");
    assert_eq!(
        WebError::InvalidCredentials.status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn unknown_path_still_404() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new().get("/items", HandlerFn::new(ok));
    let response = execute_request(
        &container,
        &router,
        env(&container, Method::GET, "/missing"),
    )
    .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn put_patch_delete_helpers_dispatch() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new()
        .put("/items/{id}", HandlerFn::new(ok))
        .patch("/items/{id}", HandlerFn::new(ok))
        .delete("/items/{id}", HandlerFn::new(ok));

    for method in [Method::PUT, Method::PATCH, Method::DELETE] {
        let response =
            execute_request(&container, &router, env(&container, method, "/items/1")).await;
        assert_eq!(response.status, StatusCode::OK);
    }
}
