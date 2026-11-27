//! Write-path audit trail (who / when / resource / before-after).

use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub type AuditFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub id: String,
    pub at_unix: u64,
    pub actor_user_id: Option<String>,
    pub resource_id: String,
    pub record_id: Option<String>,
    pub action: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

impl AuditEntry {
    pub fn new(
        actor_user_id: Option<String>,
        resource_id: impl Into<String>,
        record_id: Option<String>,
        action: impl Into<String>,
        before: Option<Value>,
        after: Option<Value>,
    ) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Self {
            id: format!("aud_{nanos}"),
            at_unix: (nanos / 1_000_000_000) as u64,
            actor_user_id,
            resource_id: resource_id.into(),
            record_id,
            action: action.into(),
            before,
            after,
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "at": self.at_unix,
            "actor_user_id": self.actor_user_id,
            "resource_id": self.resource_id,
            "record_id": self.record_id,
            "action": self.action,
            "before": self.before,
            "after": self.after,
        })
    }
}

/// Pluggable audit sink — memory for demos, Postgres via `postgres` feature.
pub trait AuditSink: Send + Sync {
    fn append(&self, entry: AuditEntry) -> AuditFuture<'_, ()>;
    fn list_recent(&self, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>>;
}

#[derive(Default)]
pub struct MemoryAuditLog {
    entries: Mutex<Vec<AuditEntry>>,
}

impl MemoryAuditLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }
}

impl AuditSink for MemoryAuditLog {
    fn append(&self, entry: AuditEntry) -> AuditFuture<'_, ()> {
        Box::pin(async move {
            self.entries.lock().expect("poison").push(entry);
        })
    }

    fn list_recent(&self, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move {
            let guard = self.entries.lock().expect("poison");
            let len = guard.len();
            let start = len.saturating_sub(limit);
            guard[start..].iter().rev().cloned().collect()
        })
    }
}
