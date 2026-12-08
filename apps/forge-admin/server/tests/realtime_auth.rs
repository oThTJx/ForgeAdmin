//! Realtime WebSocket auth + Origin gates (host route shape).

use axum::response::IntoResponse;
use forge_admin_server::http as host_http;
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_kernel::di::ContainerBuilder;
use forge_module_messaging::{RealtimeHub, SharedRealtimeHub};
use forge_web::{HandlerFn, Method, OriginPolicy, Router};
use forge_web_axum::{build_router, serve_with_shutdown, ForgeAxumState};
use futures_util::StreamExt;
use http::{HeaderValue, Request, StatusCode};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

fn host_shaped_router() -> Router {
    Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .named(
            "host.realtime.ws",
            Method::GET,
            "/realtime/ws",
            HandlerFn::new(host_http::realtime_ws),
        )
}

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn authed_container() -> (forge_kernel::di::Container, String) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret123").unwrap();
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
    let session = auth.login("alice", "secret123").await.unwrap();

    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<Arc<OriginPolicy>>(|| Ok(Arc::new(OriginPolicy::same_origin())))
        .unwrap();
    // Handler injects SharedRealtimeHub; product host binds it in wiring/di.
    b.singleton::<SharedRealtimeHub>(|| Ok(Arc::new(RealtimeHub::new())))
        .unwrap();
    (b.build().unwrap(), session.session_id)
}

#[tokio::test]
async fn missing_cookie_returns_401() {
    let (container, _) = authed_container().await;
    let addr = free_addr().await;
    let state = ForgeAxumState::new(container, host_shaped_router());
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;

    let url = format!("ws://{addr}/realtime/ws");
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        http::header::ORIGIN,
        HeaderValue::from_str(&format!("http://{addr}")).unwrap(),
    );
    let result = tokio_tungstenite::connect_async(req).await;
    assert!(result.is_err(), "anonymous must not upgrade");
    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn foreign_origin_returns_403_before_upgrade() {
    let (container, token) = authed_container().await;
    let addr = free_addr().await;
    let state = ForgeAxumState::new(container, host_shaped_router());
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;

    let url = format!("ws://{addr}/realtime/ws");
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        http::header::COOKIE,
        HeaderValue::from_str(&format!("{SESSION_COOKIE_NAME}={token}")).unwrap(),
    );
    req.headers_mut().insert(
        http::header::ORIGIN,
        HeaderValue::from_static("https://evil.example"),
    );
    let err = tokio_tungstenite::connect_async(req)
        .await
        .expect_err("foreign origin must fail");
    let msg = format!("{err}");
    assert!(
        msg.contains("403") || msg.contains("Forbidden") || msg.contains("origin"),
        "{msg}"
    );
    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn valid_session_cookie_upgrades() {
    let (container, token) = authed_container().await;
    let addr = free_addr().await;
    let state = ForgeAxumState::new(container, host_shaped_router());
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;

    let url = format!("ws://{addr}/realtime/ws");
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        http::header::COOKIE,
        HeaderValue::from_str(&format!("{SESSION_COOKIE_NAME}={token}")).unwrap(),
    );
    req.headers_mut().insert(
        http::header::ORIGIN,
        HeaderValue::from_str(&format!("http://{addr}")).unwrap(),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(req)
        .await
        .expect("authed same-origin upgrade");
    // Product hub greets with realtime.hello (text ping is not echoed).
    let hello = ws.next().await.unwrap().unwrap();
    let Message::Text(body) = hello else {
        panic!("expected text hello, got {hello:?}");
    };
    assert!(
        body.contains("realtime.hello") && body.contains("u1"),
        "unexpected hello: {body}"
    );
    let _ = ws.close(None).await;
    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn invalid_cookie_returns_401_via_http_probe() {
    let (container, _) = authed_container().await;
    let state = ForgeAxumState::new(container, host_shaped_router());
    let req = Request::builder()
        .method("GET")
        .uri("/realtime/ws")
        .header(http::header::HOST, "127.0.0.1:9")
        .header(http::header::ORIGIN, "http://127.0.0.1:9")
        .header(http::header::COOKIE, format!("{SESSION_COOKIE_NAME}=bad"))
        .body(axum::body::Body::empty())
        .unwrap();
    let response = build_router(state)
        .oneshot(req)
        .await
        .unwrap()
        .into_response();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
