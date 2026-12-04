use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, CurrentUser, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_kernel::core::AttrMap;
use forge_kernel::di::ContainerBuilder;
use forge_web::{execute_request, HandlerFn, Json, RequestIdMiddleware, RequestParts, Router};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use std::sync::Arc;

async fn public() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

async fn me(user: CurrentUser) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "user_id": user.user.id }))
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
            peer: None,
        },
        bytes::Bytes::new(),
        container.clone(),
        scope,
    )
}

#[tokio::test]
async fn optional_middleware_attaches_session_for_current_user() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password,
            status: UserStatus::Active,
            permissions: vec!["*".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let session = auth.login("alice", "secret").await.unwrap();

    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    let container = b.build().unwrap();

    let router = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::optional()))
        .get("/me", HandlerFn::new(me));

    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", session.session_id)).unwrap(),
    );
    let response = execute_request(&container, &router, env_req(&container, "/me", headers)).await;
    assert_eq!(response.status, StatusCode::OK);
}

#[tokio::test]
async fn required_middleware_rejects_anonymous() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth = shared_auth(AuthService::new(users, sessions));
    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    let container = b.build().unwrap();

    let router = Router::new()
        .layer(Arc::new(RequestIdMiddleware::new()))
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .get("/public", HandlerFn::new(public));

    let response = execute_request(
        &container,
        &router,
        env_req(&container, "/public", HeaderMap::new()),
    )
    .await;
    assert_eq!(response.status, StatusCode::UNAUTHORIZED);
    let body = match &response.body {
        forge_web::ResponseBody::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
        _ => String::new(),
    };
    assert!(body.contains("unauthorized"));
    assert!(body.contains("\"code\""));
}

#[tokio::test]
async fn optional_allows_anonymous_public() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth = shared_auth(AuthService::new(users, sessions));
    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    let container = b.build().unwrap();

    let router = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::optional()))
        .get("/public", HandlerFn::new(public));

    let response = execute_request(
        &container,
        &router,
        env_req(&container, "/public", HeaderMap::new()),
    )
    .await;
    assert_eq!(response.status, StatusCode::OK);
}
