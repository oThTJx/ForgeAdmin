//! Authenticated realtime WebSocket (`GET /realtime/ws`).

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRef, State};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use forge_auth::CurrentUser;
use forge_module_messaging::SharedRealtimeHub;
use forge_web_axum::{OriginPolicy, RouteCatalog, RouterContribution, WebError};
use http::{header, HeaderMap, Method};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone)]
pub struct RealtimeState {
    pub hub: SharedRealtimeHub,
    pub policy: Arc<OriginPolicy>,
}

impl FromRef<RealtimeState> for SharedRealtimeHub {
    fn from_ref(state: &RealtimeState) -> Self {
        state.hub.clone()
    }
}

impl FromRef<RealtimeState> for Arc<OriginPolicy> {
    fn from_ref(state: &RealtimeState) -> Self {
        state.policy.clone()
    }
}

/// `GET /realtime/ws` — Origin policy then WebSocket upgrade (per-user messaging hub).
pub async fn realtime_ws(
    State(state): State<RealtimeState>,
    user: CurrentUser,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<impl IntoResponse, WebError> {
    state
        .policy
        .check(headers.get(header::ORIGIN), headers.get(header::HOST))?;
    let user_id = user.user.id.clone();
    let binding = user.tenant.clone();
    let hub = state.hub.clone();
    Ok(upgrade
        .max_message_size(1024 * 1024)
        .max_frame_size(1024 * 1024)
        .on_upgrade(move |socket| handle_socket(socket, user_id, binding, hub)))
}

fn extract_payload_seq(value: &serde_json::Value) -> Option<i64> {
    value
        .get("payload")
        .and_then(|p| p.get("seq"))
        .and_then(|s| s.as_i64())
        .or_else(|| value.get("seq").and_then(|s| s.as_i64()))
}

async fn handle_socket(
    mut socket: WebSocket,
    user_id: String,
    binding: forge_auth::TenantBinding,
    hub: SharedRealtimeHub,
) {
    let key = forge_module_messaging::RealtimeKey::new(user_id.clone(), binding.clone());
    let mut rx = hub.subscribe(&key);
    let mut last_sent_seq: Option<i64> = None;
    let hello = json!({
        "type": "realtime.hello",
        "user_id": user_id,
        "binding": {
            "kind": binding.binding_kind(),
            "tenant_id": binding.as_tenant_id(),
        },
    })
    .to_string();
    if socket.send(Message::Text(hello.into())).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(p))) => {
                        if socket.send(Message::Pong(p)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Text(_))) => {
                        // Ignore client text keepalives (product hub does not echo).
                    }
                    Some(Ok(other)) => {
                        if socket.send(other).await.is_err() {
                            break;
                        }
                    }
                    Some(Err(_)) => break,
                }
            }
            event = rx.recv() => {
                match event {
                    Ok(value) => {
                        if let Some(seq) = extract_payload_seq(&value) {
                            last_sent_seq = Some(seq);
                        }
                        let body = value.to_string();
                        if socket.send(Message::Text(body.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let after_seq = last_sent_seq.unwrap_or(0);
                        let gap = json!({
                            "type": "realtime.gap",
                            "after_seq": after_seq,
                        })
                        .to_string();
                        if socket.send(Message::Text(gap.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

/// Protected realtime routes (state already applied).
pub fn protected_routes(state: RealtimeState) -> RouterContribution {
    let catalog = RouteCatalog::new().route(Method::GET, "/realtime/ws");
    let router = Router::new()
        .route("/realtime/ws", get(realtime_ws))
        .with_state(state);
    RouterContribution::new(router, catalog)
}
