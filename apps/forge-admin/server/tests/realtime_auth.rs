//! Realtime WebSocket auth + Origin gates (host route shape).

use axum::response::IntoResponse;
use axum::Router;
use forge_admin_server::http::{realtime, RealtimeState};
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_module_messaging::RealtimeHub;
use forge_web_axum::{serve_with_shutdown, OriginPolicy};
use futures_util::StreamExt;
use http::{HeaderValue, Request, StatusCode};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

fn app(auth: forge_auth::SharedAuth, hub: Arc<RealtimeHub>) -> Router {
    let mounted = realtime::protected_routes(RealtimeState {
        hub,
        policy: Arc::new(OriginPolicy::same_origin()),
    });
    Router::new()
        .merge(mounted.router)
        .layer(auth_session_required(auth))
}

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn authed() -> (forge_auth::SharedAuth, String, Arc<RealtimeHub>) {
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
    (auth, session.session_id, Arc::new(RealtimeHub::new()))
}

#[tokio::test]
async fn missing_cookie_returns_401() {
    let (auth, _, hub) = authed().await;
    let addr = free_addr().await;
    let router = app(auth, hub);
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async move {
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
    let (auth, token, hub) = authed().await;
    let addr = free_addr().await;
    let router = app(auth, hub);
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async move {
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
    let (auth, token, hub) = authed().await;
    let addr = free_addr().await;
    let router = app(auth, hub);
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async move {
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
    let (auth, _, hub) = authed().await;
    let router = app(auth, hub);
    let req = Request::builder()
        .method("GET")
        .uri("/realtime/ws")
        .header(http::header::HOST, "127.0.0.1:9")
        .header(http::header::ORIGIN, "http://127.0.0.1:9")
        .header(http::header::COOKIE, format!("{SESSION_COOKIE_NAME}=bad"))
        .body(axum::body::Body::empty())
        .unwrap();
    let response = router.oneshot(req).await.unwrap().into_response();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
