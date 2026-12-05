//! Idempotent payment webhook ledger.

use std::collections::BTreeMap;
use std::sync::Arc;

#[async_trait::async_trait]
pub trait PaymentEventStore: Send + Sync {
    /// Returns true if this event id was newly recorded.
    async fn claim(&self, provider: &str, event_id: &str, summary: &str) -> Result<bool, String>;
}

pub struct MemoryPaymentEventStore {
    seen: tokio::sync::Mutex<BTreeMap<(String, String), String>>,
}

impl MemoryPaymentEventStore {
    pub fn new() -> Self {
        Self {
            seen: tokio::sync::Mutex::new(BTreeMap::new()),
        }
    }
}

impl Default for MemoryPaymentEventStore {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PaymentEventStore for MemoryPaymentEventStore {
    async fn claim(&self, provider: &str, event_id: &str, summary: &str) -> Result<bool, String> {
        let mut g = self.seen.lock().await;
        let key = (provider.to_string(), event_id.to_string());
        if g.contains_key(&key) {
            return Ok(false);
        }
        g.insert(key, summary.to_string());
        Ok(true)
    }
}

pub type SharedPaymentEvents = Arc<dyn PaymentEventStore>;

pub struct PaymentEventStoreSlot(pub Arc<dyn PaymentEventStore>);

#[cfg(feature = "postgres")]
mod pg {
    use super::PaymentEventStore;
    use forge_data_postgres::PgDatabase;

    pub struct PgPaymentEventStore {
        db: PgDatabase,
    }

    impl PgPaymentEventStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    #[async_trait::async_trait]
    impl PaymentEventStore for PgPaymentEventStore {
        async fn claim(
            &self,
            provider: &str,
            event_id: &str,
            summary: &str,
        ) -> Result<bool, String> {
            let result = sqlx::query(
                r#"INSERT INTO forge_payment_webhook_events (provider, event_id, summary)
                   VALUES ($1, $2, $3)
                   ON CONFLICT (provider, event_id) DO NOTHING"#,
            )
            .bind(provider)
            .bind(event_id)
            .bind(summary)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(result.rows_affected() > 0)
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgPaymentEventStore;
