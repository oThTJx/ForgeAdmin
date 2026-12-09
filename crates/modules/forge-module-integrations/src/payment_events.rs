//! Idempotent payment webhook ledger with enqueue status for redrive.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PaymentEventStatus {
    Claimed,
    Enqueued,
    EnqueueFailed,
    Ignored,
}

impl PaymentEventStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Claimed => "claimed",
            Self::Enqueued => "enqueued",
            Self::EnqueueFailed => "enqueue_failed",
            Self::Ignored => "ignored",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "enqueued" => Self::Enqueued,
            "enqueue_failed" => Self::EnqueueFailed,
            "ignored" => Self::Ignored,
            _ => Self::Claimed,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaymentEvent {
    pub provider: String,
    pub event_id: String,
    pub summary: String,
    pub status: PaymentEventStatus,
    pub out_trade_no: Option<String>,
    pub amount_cents: Option<u64>,
    pub trade_state: Option<String>,
    pub enqueue_error: Option<String>,
    pub created_at_unix: u64,
}

#[derive(Clone, Debug, Default)]
pub struct PaymentEventFilter {
    pub provider: Option<String>,
    pub status: Option<PaymentEventStatus>,
}

/// Inputs for an idempotent payment webhook claim.
#[derive(Debug, Clone)]
pub struct SettlementClaim<'a> {
    pub provider: &'a str,
    pub event_id: &'a str,
    pub summary: &'a str,
    pub out_trade_no: Option<&'a str>,
    pub amount_cents: Option<u64>,
    pub trade_state: Option<&'a str>,
    pub status: PaymentEventStatus,
}

#[async_trait::async_trait]
pub trait PaymentEventStore: Send + Sync {
    /// Returns true if this event id was newly recorded.
    async fn claim(&self, provider: &str, event_id: &str, summary: &str) -> Result<bool, String>;

    async fn claim_settlement(&self, claim: SettlementClaim<'_>) -> Result<bool, String>;

    async fn mark_enqueued(&self, provider: &str, event_id: &str) -> Result<(), String>;

    async fn mark_enqueue_failed(
        &self,
        provider: &str,
        event_id: &str,
        error: &str,
    ) -> Result<(), String>;

    async fn get(&self, provider: &str, event_id: &str) -> Result<Option<PaymentEvent>, String>;

    async fn list(&self, offset: u64, limit: u64) -> Result<(Vec<PaymentEvent>, u64), String>;

    async fn list_filtered(
        &self,
        offset: u64,
        limit: u64,
        filter: &PaymentEventFilter,
    ) -> Result<(Vec<PaymentEvent>, u64), String>;

    /// Events that need a payment.settled job retry.
    async fn list_redriveable(&self, limit: u64) -> Result<Vec<PaymentEvent>, String>;
}

pub struct MemoryPaymentEventStore {
    seen: tokio::sync::Mutex<BTreeMap<(String, String), PaymentEvent>>,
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
        self.claim_settlement(SettlementClaim {
            provider,
            event_id,
            summary,
            out_trade_no: None,
            amount_cents: None,
            trade_state: None,
            status: PaymentEventStatus::Claimed,
        })
        .await
    }

    async fn claim_settlement(&self, claim: SettlementClaim<'_>) -> Result<bool, String> {
        let mut g = self.seen.lock().await;
        let key = (claim.provider.to_string(), claim.event_id.to_string());
        if g.contains_key(&key) {
            return Ok(false);
        }
        g.insert(
            key,
            PaymentEvent {
                provider: claim.provider.into(),
                event_id: claim.event_id.into(),
                summary: claim.summary.into(),
                status: claim.status,
                out_trade_no: claim.out_trade_no.map(str::to_string),
                amount_cents: claim.amount_cents,
                trade_state: claim.trade_state.map(str::to_string),
                enqueue_error: None,
                created_at_unix: unix_now(),
            },
        );
        Ok(true)
    }

    async fn mark_enqueued(&self, provider: &str, event_id: &str) -> Result<(), String> {
        let mut g = self.seen.lock().await;
        if let Some(row) = g.get_mut(&(provider.to_string(), event_id.to_string())) {
            row.status = PaymentEventStatus::Enqueued;
            row.enqueue_error = None;
        }
        Ok(())
    }

    async fn mark_enqueue_failed(
        &self,
        provider: &str,
        event_id: &str,
        error: &str,
    ) -> Result<(), String> {
        let mut g = self.seen.lock().await;
        if let Some(row) = g.get_mut(&(provider.to_string(), event_id.to_string())) {
            row.status = PaymentEventStatus::EnqueueFailed;
            row.enqueue_error = Some(error.into());
        }
        Ok(())
    }

    async fn get(&self, provider: &str, event_id: &str) -> Result<Option<PaymentEvent>, String> {
        Ok(self
            .seen
            .lock()
            .await
            .get(&(provider.to_string(), event_id.to_string()))
            .cloned())
    }

    async fn list(&self, offset: u64, limit: u64) -> Result<(Vec<PaymentEvent>, u64), String> {
        self.list_filtered(offset, limit, &PaymentEventFilter::default())
            .await
    }

    async fn list_filtered(
        &self,
        offset: u64,
        limit: u64,
        filter: &PaymentEventFilter,
    ) -> Result<(Vec<PaymentEvent>, u64), String> {
        let mut rows: Vec<_> = self.seen.lock().await.values().cloned().collect();
        rows.retain(|row| {
            filter
                .provider
                .as_deref()
                .is_none_or(|provider| row.provider == provider)
                && filter
                    .status
                    .as_ref()
                    .is_none_or(|status| &row.status == status)
        });
        rows.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix));
        let total = rows.len() as u64;
        let items = rows
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();
        Ok((items, total))
    }

    async fn list_redriveable(&self, limit: u64) -> Result<Vec<PaymentEvent>, String> {
        let mut rows: Vec<_> = self
            .seen
            .lock()
            .await
            .values()
            .filter(|e| {
                matches!(
                    e.status,
                    PaymentEventStatus::Claimed | PaymentEventStatus::EnqueueFailed
                )
            })
            .cloned()
            .collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix));
        rows.truncate(limit as usize);
        Ok(rows)
    }
}

pub type SharedPaymentEvents = Arc<dyn PaymentEventStore>;

#[derive(Clone)]
pub struct PaymentEventStoreSlot(pub Arc<dyn PaymentEventStore>);

/// Keep Value available for summary JSON helpers.
#[allow(dead_code)]
fn _touch_value(v: Value) -> Value {
    v
}

#[cfg(feature = "postgres")]
mod pg {
    use super::{
        PaymentEvent, PaymentEventFilter, PaymentEventStatus, PaymentEventStore, SettlementClaim,
    };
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
            self.claim_settlement(SettlementClaim {
                provider,
                event_id,
                summary,
                out_trade_no: None,
                amount_cents: None,
                trade_state: None,
                status: PaymentEventStatus::Claimed,
            })
            .await
        }

        async fn claim_settlement(&self, claim: SettlementClaim<'_>) -> Result<bool, String> {
            let result = sqlx::query(
                r#"INSERT INTO forge_payment_webhook_events
                     (provider, event_id, summary, status, out_trade_no, amount_cents, trade_state)
                   VALUES ($1, $2, $3, $4, $5, $6, $7)
                   ON CONFLICT (provider, event_id) DO NOTHING"#,
            )
            .bind(claim.provider)
            .bind(claim.event_id)
            .bind(claim.summary)
            .bind(claim.status.as_str())
            .bind(claim.out_trade_no)
            .bind(claim.amount_cents.map(|v| v as i64))
            .bind(claim.trade_state)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(result.rows_affected() > 0)
        }

        async fn mark_enqueued(&self, provider: &str, event_id: &str) -> Result<(), String> {
            sqlx::query(
                r#"UPDATE forge_payment_webhook_events
                   SET status = 'enqueued', enqueue_error = NULL
                   WHERE provider = $1 AND event_id = $2"#,
            )
            .bind(provider)
            .bind(event_id)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        }

        async fn mark_enqueue_failed(
            &self,
            provider: &str,
            event_id: &str,
            error: &str,
        ) -> Result<(), String> {
            sqlx::query(
                r#"UPDATE forge_payment_webhook_events
                   SET status = 'enqueue_failed', enqueue_error = $3
                   WHERE provider = $1 AND event_id = $2"#,
            )
            .bind(provider)
            .bind(event_id)
            .bind(error)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        }

        async fn get(
            &self,
            provider: &str,
            event_id: &str,
        ) -> Result<Option<PaymentEvent>, String> {
            let row = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    String,
                    String,
                    Option<String>,
                    Option<i64>,
                    Option<String>,
                    Option<String>,
                    i64,
                ),
            >(
                r#"SELECT provider, event_id, summary, status, out_trade_no, amount_cents,
                          trade_state, enqueue_error,
                          EXTRACT(EPOCH FROM created_at)::bigint
                   FROM forge_payment_webhook_events
                   WHERE provider = $1 AND event_id = $2"#,
            )
            .bind(provider)
            .bind(event_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(row.map(|r| PaymentEvent {
                provider: r.0,
                event_id: r.1,
                summary: r.2,
                status: PaymentEventStatus::parse(&r.3),
                out_trade_no: r.4,
                amount_cents: r.5.map(|v| v.max(0) as u64),
                trade_state: r.6,
                enqueue_error: r.7,
                created_at_unix: r.8.max(0) as u64,
            }))
        }

        async fn list(&self, offset: u64, limit: u64) -> Result<(Vec<PaymentEvent>, u64), String> {
            self.list_filtered(offset, limit, &PaymentEventFilter::default())
                .await
        }

        async fn list_filtered(
            &self,
            offset: u64,
            limit: u64,
            filter: &PaymentEventFilter,
        ) -> Result<(Vec<PaymentEvent>, u64), String> {
            let provider = filter.provider.as_deref();
            let status = filter.status.as_ref().map(PaymentEventStatus::as_str);
            let (total,): (i64,) = sqlx::query_as(
                r#"SELECT COUNT(*) FROM forge_payment_webhook_events
                   WHERE ($1::text IS NULL OR provider = $1)
                     AND ($2::text IS NULL OR COALESCE(status, 'claimed') = $2)"#,
            )
            .bind(provider)
            .bind(status)
            .fetch_one(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            let rows = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    String,
                    String,
                    Option<String>,
                    Option<i64>,
                    Option<String>,
                    Option<String>,
                    i64,
                ),
            >(
                r#"SELECT provider, event_id, summary, COALESCE(status, 'claimed'), out_trade_no,
                          amount_cents, trade_state, enqueue_error,
                          EXTRACT(EPOCH FROM created_at)::bigint
                   FROM forge_payment_webhook_events
                   WHERE ($1::text IS NULL OR provider = $1)
                     AND ($2::text IS NULL OR COALESCE(status, 'claimed') = $2)
                   ORDER BY created_at DESC
                   LIMIT $3 OFFSET $4"#,
            )
            .bind(provider)
            .bind(status)
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok((
                rows.into_iter()
                    .map(|r| PaymentEvent {
                        provider: r.0,
                        event_id: r.1,
                        summary: r.2,
                        status: PaymentEventStatus::parse(&r.3),
                        out_trade_no: r.4,
                        amount_cents: r.5.map(|v| v.max(0) as u64),
                        trade_state: r.6,
                        enqueue_error: r.7,
                        created_at_unix: r.8.max(0) as u64,
                    })
                    .collect(),
                total.max(0) as u64,
            ))
        }

        async fn list_redriveable(&self, limit: u64) -> Result<Vec<PaymentEvent>, String> {
            let rows = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    String,
                    String,
                    Option<String>,
                    Option<i64>,
                    Option<String>,
                    Option<String>,
                    i64,
                ),
            >(
                r#"SELECT provider, event_id, summary, COALESCE(status, 'claimed'), out_trade_no,
                          amount_cents, trade_state, enqueue_error,
                          EXTRACT(EPOCH FROM created_at)::bigint
                   FROM forge_payment_webhook_events
                   WHERE COALESCE(status, 'claimed') IN ('claimed', 'enqueue_failed')
                   ORDER BY created_at DESC
                   LIMIT $1"#,
            )
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(rows
                .into_iter()
                .map(|r| PaymentEvent {
                    provider: r.0,
                    event_id: r.1,
                    summary: r.2,
                    status: PaymentEventStatus::parse(&r.3),
                    out_trade_no: r.4,
                    amount_cents: r.5.map(|v| v.max(0) as u64),
                    trade_state: r.6,
                    enqueue_error: r.7,
                    created_at_unix: r.8.max(0) as u64,
                })
                .collect())
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgPaymentEventStore;
