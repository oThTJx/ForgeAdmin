//! Native Axum WebSocket smoke coverage + SSE encoder unit check.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use bytes::Bytes;
use forge_web_axum::{prepare_router, SseEvent};
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as TungsteniteMessage;

async fn ws(ws: WebSocketUpgrade) -> impl IntoResponse {
    ws.on_upgrade(handle_socket)
}

async fn handle_socket(mut socket: WebSocket) {
    while let Some(Ok(msg)) = socket.recv().await {
        match msg {
            Message::Text(t) => {
                let _ = socket.send(Message::Text(t)).await;
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
}

fn app() -> Router {
    prepare_router(Router::new().route("/ws", get(ws)), 1024 * 1024)
}

#[tokio::test]
async fn websocket_echo_roundtrip() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        axum::serve(listener, app().into_make_service())
            .with_graceful_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await
            .unwrap();
    });

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    ws.send(TungsteniteMessage::Text("ping".into()))
        .await
        .unwrap();
    let reply = ws.next().await.unwrap().unwrap();
    assert_eq!(reply, TungsteniteMessage::Text("ping".into()));
    let _ = shutdown_tx.send(());
}

#[test]
fn sse_event_encodes_data_lines() {
    let encoded = SseEvent {
        id: Some("1".into()),
        event: Some("tick".into()),
        data: Bytes::from_static(b"a\nb"),
        retry: Some(Duration::from_millis(10)),
    }
    .encode();
    let text = String::from_utf8(encoded.to_vec()).unwrap();
    assert!(text.contains("id: 1\n"));
    assert!(text.contains("event: tick\n"));
    assert!(text.contains("data: a\n"));
    assert!(text.contains("data: b\n"));
}
