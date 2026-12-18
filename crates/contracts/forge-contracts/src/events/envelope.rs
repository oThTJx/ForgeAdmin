//! Versioned domain event envelope.

use crate::capability::TenantScope;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Typed, versioned domain event published through the outbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub occurred_at_ms: u64,
    /// Tenant boundary of the event (ADR-031 §7). Required: business events
    /// carry `Tenant`, only platform events may use `Global`.
    pub tenant: TenantScope,
    /// TenantProduct instance binding for product-scoped events.
    #[serde(default)]
    pub tenant_product_id: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub trace_context: BTreeMap<String, String>,
    pub payload: Value,
    /// Delivery attempts by the outbox relay (starts at 0).
    #[serde(default)]
    pub attempt: u32,
}

impl EventEnvelope {
    pub fn new(tenant: TenantScope, name: impl Into<String>, payload: Value) -> Self {
        let tenant_product_id = match &tenant {
            TenantScope::Tenant(id) => forge_kernel::core::current_tenant_product()
                .filter(|scope| &scope.tenant_id == id)
                .map(|scope| scope.tenant_product_id),
            TenantScope::Global => None,
        };
        Self {
            id: event_id(),
            name: name.into(),
            version: 1,
            occurred_at_ms: now_ms(),
            tenant,
            tenant_product_id,
            actor: None,
            trace_context: BTreeMap::new(),
            payload,
            attempt: 0,
        }
    }

    pub fn version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    pub fn with_tenant_product_id(mut self, tenant_product_id: impl Into<String>) -> Self {
        self.tenant_product_id = Some(tenant_product_id.into());
        self
    }

    pub fn actor(mut self, actor: impl Into<String>) -> Self {
        self.actor = Some(actor.into());
        self
    }

    pub fn trace(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.trace_context.insert(key.into(), value.into());
        self
    }

    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "version": self.version,
            "occurred_at_ms": self.occurred_at_ms,
            "tenant": self.tenant,
            "tenant_product_id": self.tenant_product_id,
            "actor": self.actor,
            "trace_context": self.trace_context,
            "payload": self.payload,
            "attempt": self.attempt,
        })
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn event_id() -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    std::time::Instant::now().hash(&mut h);
    std::thread::current().id().hash(&mut h);
    let a = h.finish();
    let mut h2 = DefaultHasher::new();
    (a, std::process::id()).hash(&mut h2);
    let b = h2.finish();
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        (a >> 32) as u32,
        ((a >> 16) & 0xffff) as u16,
        (a & 0x0fff) as u16,
        ((b >> 48) as u16 & 0x3fff) | 0x8000,
        b & 0xffffffffffff
    )
}
