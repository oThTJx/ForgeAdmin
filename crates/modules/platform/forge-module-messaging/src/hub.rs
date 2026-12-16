//! Best-effort in-process realtime fan-out (single-node MVP).
//!
//! Tenancy (ADR-031 §13): subscriptions are keyed by `(user, TenantBinding)`.
//! A socket only receives messages published for its own binding; a `Global`
//! (platform) socket receives platform events only. There is no cross-tenant
//! delivery path.

use forge_auth::TenantBinding;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tokio::sync::broadcast;

const CAP: usize = 64;

/// Subscription / publish key: one socket per `(user, tenant binding)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RealtimeKey {
    pub user_id: String,
    pub binding: TenantBinding,
}

impl RealtimeKey {
    pub fn new(user_id: impl Into<String>, binding: TenantBinding) -> Self {
        Self {
            user_id: user_id.into(),
            binding,
        }
    }

    /// Stable text form used in hello / message envelopes.
    pub fn binding_key(&self) -> String {
        match &self.binding {
            TenantBinding::Tenant { tenant_id } => format!("tenant:{tenant_id}"),
            TenantBinding::Global => "global".into(),
        }
    }

    pub fn tenant_id(&self) -> Option<&str> {
        self.binding.as_tenant_id()
    }

    fn to_json(&self) -> Value {
        json!({
            "kind": self.binding.binding_kind(),
            "tenant_id": self.tenant_id(),
        })
    }
}

#[derive(Clone)]
pub struct RealtimeHub {
    inner: std::sync::Arc<Mutex<HashMap<RealtimeKey, broadcast::Sender<Value>>>>,
    published: std::sync::Arc<AtomicU64>,
    denied: std::sync::Arc<AtomicU64>,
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
            denied: std::sync::Arc::new(AtomicU64::new(0)),
        }
    }

    /// Total `publish_notification` calls (test / observability).
    pub fn publish_count(&self) -> u64 {
        self.published.load(Ordering::Relaxed)
    }

    /// Publishes dropped because no socket holds the target binding.
    pub fn skipped_count(&self) -> u64 {
        self.denied.load(Ordering::Relaxed)
    }

    pub fn subscribe(&self, key: &RealtimeKey) -> broadcast::Receiver<Value> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.get(key) {
            return tx.subscribe();
        }
        let (tx, rx) = broadcast::channel(CAP);
        guard.insert(key.clone(), tx);
        rx
    }

    /// Deliver a notification to the `(user, tenant)` socket only.
    pub fn publish_notification(&self, key: &RealtimeKey, payload: Value) {
        self.published.fetch_add(1, Ordering::Relaxed);
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.get(key) {
            Some(tx) => {
                let _ = tx.send(json!({
                    "type": "notification.created",
                    "tenant": key.to_json(),
                    "payload": payload,
                }));
            }
            None => {
                self.denied.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Deliver a platform event to a user's `Global` socket only (never tenant
    /// sockets).
    pub fn publish_platform(&self, user_id: &str, payload: Value) {
        let key = RealtimeKey::new(user_id, TenantBinding::Global);
        self.published.fetch_add(1, Ordering::Relaxed);
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.get(&key) {
            Some(tx) => {
                let _ = tx.send(json!({
                    "type": "platform.event",
                    "tenant": { "kind": "global", "tenant_id": null },
                    "payload": payload,
                }));
            }
            None => {
                self.denied.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

pub type SharedRealtimeHub = std::sync::Arc<RealtimeHub>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_sockets_never_cross_deliver() {
        let hub = RealtimeHub::new();
        let a = RealtimeKey::new("u1", TenantBinding::tenant("tenant-a"));
        let b = RealtimeKey::new("u1", TenantBinding::tenant("tenant-b"));
        let mut rx_a = hub.subscribe(&a);
        let mut rx_b = hub.subscribe(&b);
        hub.publish_notification(&a, json!({"id": "n1"}));
        let seen = rx_a.try_recv().expect("tenant-a receives own message");
        assert_eq!(seen["tenant"]["tenant_id"], "tenant-a");
        assert!(rx_b.try_recv().is_err(), "tenant-b must not receive");
    }

    #[test]
    fn global_socket_receives_platform_events_only() {
        let hub = RealtimeHub::new();
        let global = RealtimeKey::new("ops", TenantBinding::Global);
        let tenant = RealtimeKey::new("ops", TenantBinding::tenant("default"));
        let mut rx_global = hub.subscribe(&global);
        let mut rx_tenant = hub.subscribe(&tenant);
        hub.publish_platform("ops", json!({"id": "p1"}));
        assert!(rx_global.try_recv().is_ok());
        assert!(rx_tenant.try_recv().is_err());

        hub.publish_notification(&tenant, json!({"id": "n1"}));
        assert!(rx_global.try_recv().is_err());
    }

    #[test]
    fn unbound_publish_is_dropped() {
        let hub = RealtimeHub::new();
        hub.publish_notification(
            &RealtimeKey::new("u1", TenantBinding::tenant("tenant-a")),
            json!({}),
        );
        assert_eq!(hub.skipped_count(), 1);
    }
}
