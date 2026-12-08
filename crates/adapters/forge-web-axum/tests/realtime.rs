//! Real listener coverage for SSE streams and WebSocket upgrades.

use axum::body::Body;
use axum::response::IntoResponse;
use bytes::Bytes;
use forge_kernel::di::ContainerBuilder;
use forge_web::{
    HandlerFn, Method, Router, SseEvent, WebResponse, WebSocketConnection, WebSocketFuture,
    WebSocketHandler, WebSocketMessage, WebSocketUpgrade,
};
use forge_web_axum::{
    build_router, serve_with_shutdown, ConnectionRegistry, ForgeAxumState, RealtimeLimits,
};
use futures_util::{SinkExt, StreamExt};
use http::{Request, StatusCode};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

struct EchoWs;

impl WebSocketHandler for EchoWs {
    fn call<'a>(&'a self, mut socket: Box<dyn WebSocketConnection>) -> WebSocketFuture<'a, ()> {
        Box::pin(async move {
            while let Some(msg) = socket.recv().await? {
                match msg {
                    WebSocketMessage::Close => break,
                    other => socket.send(other).await?,
                }
            }
            socket.close().await
        })
    }
}

fn realtime_router() -> Router {
    Router::new()
        .get(
            "/sse",
            HandlerFn::new(|| async {
                let events = futures_util::stream::iter(vec![
                    Ok(SseEvent {
                        id: Some("1".into()),
                        event: Some("tick".into()),
                        data: Bytes::from_static(b"a"),
                        retry: None,
                    }),
                    Ok(SseEvent {
                        id: None,
                        event: None,
                        data: Bytes::from_static(b"b\nc"),
                        retry: Some(Duration::from_secs(1)),
                    }),
                ]);
                WebResponse::sse(Box::pin(events))
            }),
        )
        .route(
            Method::GET,
            "/ws",
            HandlerFn::new(
                |upgrade: WebSocketUpgrade| async move { upgrade.accept(Arc::new(EchoWs)) },
            ),
        )
}

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

use std::net::SocketAddr;

#[tokio::test]
async fn sse_stream_reaches_client_without_501() {
    let container = ContainerBuilder::new().build().unwrap();
    let state = ForgeAxumState::new(container, realtime_router());
    let req = Request::builder()
        .method("GET")
        .uri("/sse")
        .body(Body::empty())
        .unwrap();
    let response = build_router(state)
        .oneshot(req)
        .await
        .unwrap()
        .into_response();
    assert_ne!(response.status(), StatusCode::NOT_IMPLEMENTED);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("text/event-stream")
    );
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(text.contains("event: tick"), "{text}");
    assert!(text.contains("data: a"), "{text}");
    assert!(text.contains("data: b"), "{text}");
    assert!(text.contains("data: c"), "{text}");
}

#[tokio::test]
async fn websocket_echo_text_and_binary() {
    let addr = free_addr().await;
    let container = ContainerBuilder::new().build().unwrap();
    let connections = ConnectionRegistry::new();
    let state = ForgeAxumState::new(container, realtime_router())
        .realtime(RealtimeLimits::default())
        .connections(connections);
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    wait_listening(addr).await;

    let url = format!("ws://{addr}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .expect("connect");
    ws.send(Message::Text("hello".into())).await.unwrap();
    let msg = ws.next().await.unwrap().unwrap();
    assert_eq!(msg, Message::Text("hello".into()));
    ws.send(Message::Binary(vec![1, 2, 3].into()))
        .await
        .unwrap();
    let msg = ws.next().await.unwrap().unwrap();
    assert_eq!(msg, Message::Binary(vec![1, 2, 3].into()));
    let _ = ws.close(None).await;

    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn websocket_rejects_oversized_frame() {
    let addr = free_addr().await;
    let container = ContainerBuilder::new().build().unwrap();
    let state = ForgeAxumState::new(container, realtime_router()).realtime(RealtimeLimits {
        max_message_bytes: 16,
        ..RealtimeLimits::default()
    });
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    wait_listening(addr).await;

    let url = format!("ws://{addr}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .expect("connect");
    ws.send(Message::Binary(vec![b'x'; 64].into()))
        .await
        .unwrap();
    let closed = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(msg) = ws.next().await {
            if matches!(msg, Ok(Message::Close(_)) | Err(_)) {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(closed, "expected close after oversized frame");

    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn server_shutdown_closes_open_sockets() {
    let addr = free_addr().await;
    let container = ContainerBuilder::new().build().unwrap();
    let connections = ConnectionRegistry::new();
    let state = ForgeAxumState::new(container, realtime_router())
        .realtime(RealtimeLimits::default())
        .connections(connections.clone());
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
            connections.shutdown_all().await;
        })
        .await
    });
    wait_listening(addr).await;

    let url = format!("ws://{addr}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .expect("connect");
    let _ = shutdown_tx.send(());
    let closed = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(msg) = ws.next().await {
            if matches!(msg, Ok(Message::Close(_)) | Err(_)) {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(closed, "expected socket close on shutdown");
    let _ = serve.await;
}

async fn wait_listening(addr: SocketAddr) {
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(addr).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("server did not start on {addr}");
}
