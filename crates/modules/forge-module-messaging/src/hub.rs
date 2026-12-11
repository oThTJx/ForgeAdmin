//! Best-effort in-process realtime fan-out (single-node MVP).

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tokio::sync::broadcast;

const CAP: usize = 64;

#[derive(Clone)]
pub struct RealtimeHub {
    inner: std::sync::Arc<Mutex<HashMap<String, broadcast::Sender<Value>>>>,
    published: std::sync::Arc<AtomicU64>,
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
            published: std::sync::Arc::new(AtomicU64::new(0)),
        }
    }

    /// Total `publish_notification` calls (test / observability).
    pub fn publish_count(&self) -> u64 {
        self.published.load(Ordering::Relaxed)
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
        self.published.fetch_add(1, Ordering::Relaxed);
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
