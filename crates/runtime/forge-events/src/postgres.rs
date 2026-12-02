//! PostgreSQL [`OutboxStore`] adapter (re-exports pool store from forge-data-postgres).

use crate::error::EventResult;
use crate::outbox::{OutboxFutureResult, OutboxStore};
use forge_contracts::events::EventEnvelope;
use forge_data::Transaction;
use forge_data_postgres::{PgDatabase, PgOutboxStore as PgStore};

pub use forge_data_postgres::PG_OUTBOX_SCHEMA_SQL as SCHEMA_SQL;

#[derive(Clone)]
pub struct PgOutboxStore {
    inner: PgStore,
}

impl PgOutboxStore {
    pub fn new(db: &PgDatabase) -> Self {
        Self {
            inner: PgStore::new(db),
        }
    }

    pub async fn ensure_schema(&self) -> EventResult<()> {
        self.inner
            .ensure_schema()
            .await
            .map_err(crate::error::EventError::from)
    }
}

impl OutboxStore for PgOutboxStore {
    fn append_in<'a>(
        &'a self,
        _tx: &'a dyn Transaction,
        event: EventEnvelope,
    ) -> OutboxFutureResult<'a, ()> {
        // Generic Transaction cannot expose sqlx::Transaction; append on its own
        // short transaction. Prefer `append_in_tx` when composing with Pg UoW.
        Box::pin(async move {
            forge_data_postgres::append_event_via_pool(&self.inner, event)
                .await
                .map_err(Into::into)
        })
    }

    fn claim_batch(&self, limit: usize) -> OutboxFutureResult<'_, Vec<EventEnvelope>> {
        Box::pin(async move { self.inner.claim_batch(limit).await.map_err(Into::into) })
    }

    fn mark_published<'a>(&'a self, ids: &'a [String]) -> OutboxFutureResult<'a, ()> {
        Box::pin(async move { self.inner.mark_published(ids).await.map_err(Into::into) })
    }

    fn mark_failed<'a>(&'a self, id: &'a str, error: &'a str) -> OutboxFutureResult<'a, ()> {
        Box::pin(async move {
            self.inner
                .mark_failed(id, error)
                .await
                .map_err(Into::into)
        })
    }
}
