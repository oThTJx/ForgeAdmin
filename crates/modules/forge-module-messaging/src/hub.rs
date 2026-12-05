//! Best-effort in-process realtime fan-out (single-node MVP).

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::broadcast;

const CAP: usize = 64;

#[derive(Clone)]
pub struct RealtimeHub {
    inner: std::sync::Arc<Mutex<HashMap<String, broadcast::Sender<Value>>>>,
}

impl Default for RealtimeHub {
    fn default() -> Self {
        Self::new()
    }
}

impl RealtimeHub {
    pub fn new() -> Self {
        Self {
            inner: std::sync::Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn subscribe(&self, user_id: &str) -> broadcast::Receiver<Value> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.get(user_id) {
            return tx.subscribe();
        }
        let (tx, rx) = broadcast::channel(CAP);
        guard.insert(user_id.to_string(), tx);
        rx
    }

    pub fn publish_notification(&self, user_id: &str, payload: Value) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.get(user_id) {
            let _ = tx.send(json!({
                "type": "notification.created",
                "payload": payload,
            }));
        }
    }
}

pub type SharedRealtimeHub = std::sync::Arc<RealtimeHub>;
