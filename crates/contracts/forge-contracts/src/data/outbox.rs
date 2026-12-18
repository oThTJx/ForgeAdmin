//! Transactional outbox contract (production adapter lands in Plan 05).

use crate::capability::TenantScope;
use crate::data::error::DataResult;
use crate::data::executor::Transaction;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::time::{SystemTime, UNIX_EPOCH};

/// Domain event staged inside a unit of work; published only after commit.
#[derive(Debug, Clone)]
pub struct PendingEvent {
    pub id: String,
    /// Tenant boundary stamped on the published envelope (ADR-031 §7).
    pub tenant: TenantScope,
    /// TenantProduct instance binding captured when the event is staged.
    pub tenant_product_id: Option<String>,
    pub topic: String,
    pub payload: Value,
    pub created_at_unix: u64,
}

impl PendingEvent {
    pub fn new(tenant: TenantScope, topic: impl Into<String>, payload: Value) -> Self {
        let created_at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let tenant_product_id = match &tenant {
            TenantScope::Tenant(id) => forge_kernel::core::current_tenant_product()
                .filter(|scope| &scope.tenant_id == id)
                .map(|scope| scope.tenant_product_id),
            TenantScope::Global => None,
        };
        Self {
            id: uuid_v4(),
            tenant,
            tenant_product_id,
            topic: topic.into(),
            payload,
            created_at_unix,
        }
    }
}

fn uuid_v4() -> String {
    // Keep contracts free of the uuid crate: RFC4122 v4 from random bytes.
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

pub type OutboxFuture<'a, T> = Pin<Box<dyn Future<Output = DataResult<T>> + Send + 'a>>;

/// Appends pending events on the same connection/transaction as the business write.
pub trait OutboxAppender: Send + Sync {
    fn append_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        event: PendingEvent,
    ) -> OutboxFuture<'a, ()>;
}
