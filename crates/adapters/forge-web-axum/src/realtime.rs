//! Axum streaming / WebSocket upgrade transport.

use axum::extract::ws::{Message as AxumMessage, WebSocket, WebSocketUpgrade as AxumWsUpgrade};
use axum::extract::FromRequestParts;
use axum::response::Response as AxumResponse;
use forge_web::{
    WebError, WebSocketConnection, WebSocketFuture, WebSocketHandler, WebSocketMessage,
    WebSocketUpgrade, WebSocketUpgradePort, WebUpgrade,
};
use futures_util::SinkExt;
use http::request::Parts as HttpParts;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

/// Limits applied to upgraded WebSocket connections.
#[derive(Debug, Clone)]
pub struct RealtimeLimits {
    pub max_message_bytes: usize,
    pub heartbeat: Duration,
    pub idle_timeout: Duration,
    pub outbound_queue: usize,
}

impl Default for RealtimeLimits {
    fn default() -> Self {
        Self {
            max_message_bytes: 1024 * 1024,
            heartbeat: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(90),
            outbound_queue: 32,
        }
    }
}

/// Tracks active upgrade tasks so graceful shutdown can close them.
#[derive(Clone, Default)]
pub struct ConnectionRegistry {
    inner: Arc<Mutex<HashMap<u64, oneshot::Sender<()>>>>,
    next_id: Arc<AtomicU64>,
}

impl ConnectionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self) -> (u64, oneshot::Receiver<()>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.inner.lock().expect("poison").insert(id, tx);
        (id, rx)
    }

    pub fn unregister(&self, id: u64) {
        self.inner.lock().expect("poison").remove(&id);
    }

    pub async fn shutdown_all(&self) {
        let senders: Vec<_> = {
            let mut guard = self.inner.lock().expect("poison");
            guard.drain().map(|(_, tx)| tx).collect()
        };
        for tx in senders {
            let _ = tx.send(());
        }
    }

    pub fn active(&self) -> usize {
        self.inner.lock().expect("poison").len()
    }
}

pub(crate) struct PendingWsAccept {
    pub upgrade: AxumWsUpgrade,
    pub handler: Arc<dyn WebSocketHandler>,
    pub limits: RealtimeLimits,
    pub connections: ConnectionRegistry,
}

pub(crate) enum AdapterUpgrade {
    Pending(Box<PendingWsAccept>),
    Duplicate,
}

/// One-shot Axum upgrade port inserted into forge-web request extensions.
pub struct SharedAxumUpgradePort {
    slot: Arc<Mutex<Option<AxumWsUpgrade>>>,
    limits: RealtimeLimits,
    connections: ConnectionRegistry,
}

impl SharedAxumUpgradePort {
    pub fn new(
        upgrade: AxumWsUpgrade,
        limits: RealtimeLimits,
        connections: ConnectionRegistry,
    ) -> Self {
        Self {
            slot: Arc::new(Mutex::new(Some(upgrade))),
            limits,
            connections,
        }
    }
}

impl WebSocketUpgradePort for SharedAxumUpgradePort {
    fn take_upgrade(&self) -> Result<WebSocketUpgrade, WebError> {
        let slot = self.slot.clone();
        let limits = self.limits.clone();
        let connections = self.connections.clone();
        Ok(WebSocketUpgrade::from_factory(move |handler| {
            match slot.lock().expect("poison").take() {
                Some(upgrade) => {
                    WebUpgrade::new(AdapterUpgrade::Pending(Box::new(PendingWsAccept {
                        upgrade,
                        handler,
                        limits,
                        connections,
                    })))
                }
                None => WebUpgrade::new(AdapterUpgrade::Duplicate),
            }
        }))
    }
}

pub(crate) fn is_websocket_upgrade(parts: &HttpParts) -> bool {
    let upgrade = parts
        .headers
        .get(http::header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.eq_ignore_ascii_case("websocket"))
        .unwrap_or(false);
    let connection = parts
        .headers
        .get(http::header::CONNECTION)
        .and_then(|v| v.to_str().ok())
        .map(|s| {
            s.split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
        })
        .unwrap_or(false);
    upgrade && connection
}

pub(crate) async fn extract_axum_ws(
    mut parts: HttpParts,
) -> Result<(HttpParts, AxumWsUpgrade), WebError> {
    let upgrade = AxumWsUpgrade::from_request_parts(&mut parts, &())
        .await
        .map_err(|e| WebError::BadRequest(format!("websocket upgrade: {e}")))?;
    Ok((parts, upgrade))
}

pub(crate) fn finish_ws_upgrade(pending: PendingWsAccept) -> AxumResponse {
    let PendingWsAccept {
        upgrade,
        handler,
        limits,
        connections,
    } = pending;
    upgrade
        .max_message_size(limits.max_message_bytes)
        .on_upgrade(move |socket| async move {
            run_socket(socket, handler, limits, connections).await;
        })
}

async fn run_socket(
    socket: WebSocket,
    handler: Arc<dyn WebSocketHandler>,
    limits: RealtimeLimits,
    connections: ConnectionRegistry,
) {
    let (id, cancel) = connections.register();
    let conn = AxumWebSocketConnection {
        inner: socket,
        limits,
        cancel,
    };
    let _ = handler.call(Box::new(conn)).await;
    connections.unregister(id);
}

struct AxumWebSocketConnection {
    inner: WebSocket,
    limits: RealtimeLimits,
    cancel: oneshot::Receiver<()>,
}

impl WebSocketConnection for AxumWebSocketConnection {
    fn recv<'a>(&'a mut self) -> WebSocketFuture<'a, Option<WebSocketMessage>> {
        Box::pin(async move {
            loop {
                let next = tokio::select! {
                    _ = &mut self.cancel => {
                        let _ = self.inner.close().await;
                        return Ok(Some(WebSocketMessage::Close));
                    }
                    msg = self.inner.recv() => msg,
                };
                match next {
                    None => return Ok(None),
                    Some(Ok(AxumMessage::Text(t))) => {
                        if t.len() > self.limits.max_message_bytes {
                            let _ = self.inner.close().await;
                            return Err(WebError::BadRequest("websocket text too large".into()));
                        }
                        return Ok(Some(WebSocketMessage::Text(t.to_string())));
                    }
                    Some(Ok(AxumMessage::Binary(b))) => {
                        if b.len() > self.limits.max_message_bytes {
                            let _ = self.inner.close().await;
                            return Err(WebError::BadRequest("websocket binary too large".into()));
                        }
                        return Ok(Some(WebSocketMessage::Binary(b)));
                    }
                    Some(Ok(AxumMessage::Ping(p))) => {
                        let _ = self.inner.send(AxumMessage::Pong(p)).await;
                    }
                    Some(Ok(AxumMessage::Pong(_))) => {}
                    Some(Ok(AxumMessage::Close(_))) => {
                        return Ok(Some(WebSocketMessage::Close));
                    }
                    Some(Err(e)) => {
                        return Err(WebError::Internal(format!("websocket recv: {e}")));
                    }
                }
            }
        })
    }

    fn send<'a>(&'a mut self, message: WebSocketMessage) -> WebSocketFuture<'a, ()> {
        Box::pin(async move {
            let axum_msg = match message {
                WebSocketMessage::Text(t) => AxumMessage::Text(t.into()),
                WebSocketMessage::Binary(b) => AxumMessage::Binary(b),
                WebSocketMessage::Close => {
                    self.inner
                        .close()
                        .await
                        .map_err(|e| WebError::Internal(format!("websocket close: {e}")))?;
                    return Ok(());
                }
            };
            self.inner
                .send(axum_msg)
                .await
                .map_err(|e| WebError::Internal(format!("websocket send: {e}")))
        })
    }

    fn close<'a>(&'a mut self) -> WebSocketFuture<'a, ()> {
        Box::pin(async move {
            self.inner
                .close()
                .await
                .map_err(|e| WebError::Internal(format!("websocket close: {e}")))
        })
    }
}

pub(crate) fn stream_body(stream: forge_web::ByteStream) -> axum::body::Body {
    use futures_util::TryStreamExt;
    let mapped = stream.map_err(|e| std::io::Error::other(e.to_string()));
    axum::body::Body::from_stream(mapped)
}

/// Exclude SSE and WebSocket upgrades from gzip compression.
pub fn should_compress(
    status: http::StatusCode,
    version: http::Version,
    headers: &http::HeaderMap,
) -> bool {
    if status == http::StatusCode::SWITCHING_PROTOCOLS {
        return false;
    }
    if headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("text/event-stream"))
    {
        return false;
    }
    if headers
        .get(http::header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|u| u.eq_ignore_ascii_case("websocket"))
    {
        return false;
    }
    version != http::Version::HTTP_10 && status != http::StatusCode::NO_CONTENT
}
