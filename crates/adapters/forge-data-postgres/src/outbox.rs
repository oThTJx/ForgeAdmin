//! PostgreSQL transactional outbox store.

use crate::pool::PgDatabase;
use forge_contracts::events::EventEnvelope;
use forge_data::{DataError, DataResult, Statement, Transaction, Value};
use serde_json::Value as JsonValue;
use sqlx::PgPool;

/// Default claim lease used when reclaiming outbox rows.
pub const DEFAULT_CLAIM_LEASE_SECS: i64 = 60;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_outbox (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    version INT NOT NULL,
    occurred_at_ms BIGINT NOT NULL,
    actor TEXT,
    trace_context JSONB NOT NULL DEFAULT '{}'::jsonb,
    payload JSONB NOT NULL,
    attempt INT NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'pending',
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    published_at TIMESTAMPTZ,
    claimed_at TIMESTAMPTZ,
    claim_expires_at TIMESTAMPTZ
);
ALTER TABLE forge_outbox ADD COLUMN IF NOT EXISTS claimed_at TIMESTAMPTZ;
ALTER TABLE forge_outbox ADD COLUMN IF NOT EXISTS claim_expires_at TIMESTAMPTZ;
CREATE INDEX IF NOT EXISTS forge_outbox_claim_idx
    ON forge_outbox (created_at)
    WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS forge_outbox_claim_expire_idx
    ON forge_outbox (claim_expires_at)
    WHERE status = 'claimed';
"#;

fn map_err(err: sqlx::Error) -> DataError {
    DataError::Message(err.to_string())
}

/// Appends [`EventEnvelope`] rows inside a Postgres transaction / pool.
#[derive(Clone)]
pub struct PgOutboxStore {
    pool: PgPool,
}

impl PgOutboxStore {
    pub fn new(db: &PgDatabase) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    pub async fn ensure_schema(&self) -> DataResult<()> {
        sqlx::raw_sql(SCHEMA_SQL)
            .execute(&self.pool)
            .await
            .map_err(map_err)?;
        Ok(())
    }

    pub async fn append_in_tx(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        event: &EventEnvelope,
    ) -> DataResult<()> {
        let trace = serde_json::to_value(&event.trace_context)
            .map_err(|e| DataError::Message(e.to_string()))?;
        sqlx::query(
            "INSERT INTO forge_outbox
                (id, name, version, occurred_at_ms, actor, trace_context, payload, attempt, status)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'pending')
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(&event.id)
        .bind(&event.name)
        .bind(event.version as i32)
        .bind(event.occurred_at_ms as i64)
        .bind(&event.actor)
        .bind(trace)
        .bind(&event.payload)
        .bind(event.attempt as i32)
        .execute(&mut **tx)
        .await
        .map_err(map_err)?;
        Ok(())
    }

    /// Claim pending or expired-claim rows with `FOR UPDATE SKIP LOCKED`.
    pub async fn claim_batch(&self, limit: usize) -> DataResult<Vec<EventEnvelope>> {
        self.claim_batch_with_lease(limit, DEFAULT_CLAIM_LEASE_SECS)
            .await
    }

    pub async fn claim_batch_with_lease(
        &self,
        limit: usize,
        lease_secs: i64,
    ) -> DataResult<Vec<EventEnvelope>> {
        let lease_secs = lease_secs.max(1);
        let mut tx = self.pool.begin().await.map_err(map_err)?;
        let rows = sqlx::query_as::<
            _,
            (
                String,
                String,
                i32,
                i64,
                Option<String>,
                JsonValue,
                JsonValue,
                i32,
            ),
        >(
            "WITH candidate AS (
                SELECT id FROM forge_outbox
                WHERE status = 'pending'
                   OR (status = 'claimed' AND claim_expires_at IS NOT NULL
                       AND claim_expires_at <= NOW())
                ORDER BY created_at ASC
                FOR UPDATE SKIP LOCKED
                LIMIT $1
             )
             UPDATE forge_outbox o
             SET status = 'claimed',
                 attempt = o.attempt + 1,
                 claimed_at = NOW(),
                 claim_expires_at = NOW() + make_interval(secs => $2)
             FROM candidate c
             WHERE o.id = c.id
             RETURNING o.id, o.name, o.version, o.occurred_at_ms, o.actor,
                       o.trace_context, o.payload, o.attempt",
        )
        .bind(limit as i64)
        .bind(lease_secs as f64)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;

        Ok(rows
            .into_iter()
            .map(
                |(id, name, version, occurred_at_ms, actor, trace_context, payload, attempt)| {
                    let trace = serde_json::from_value(trace_context).unwrap_or_default();
                    EventEnvelope {
                        id,
                        name,
                        version: version as u32,
                        occurred_at_ms: occurred_at_ms as u64,
                        actor,
                        trace_context: trace,
                        payload,
                        attempt: attempt as u32,
                    }
                },
            )
            .collect())
    }

    pub async fn mark_published(&self, ids: &[String]) -> DataResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        sqlx::query(
            "UPDATE forge_outbox
             SET status = 'published', published_at = NOW(), last_error = NULL
             WHERE id = ANY($1)",
        )
        .bind(ids)
        .execute(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(())
    }

    pub async fn mark_failed(&self, id: &str, error: &str) -> DataResult<()> {
        sqlx::query(
            "UPDATE forge_outbox
             SET status = 'pending', last_error = $2
             WHERE id = $1",
        )
        .bind(id)
        .bind(error)
        .execute(&self.pool)
        .await
        .map_err(map_err)?;
        Ok(())
    }
}

/// Append an outbox row through a generic [`Transaction`] (same UoW as business writes).
pub async fn append_event_in(tx: &dyn Transaction, event: &EventEnvelope) -> DataResult<()> {
    let trace = serde_json::to_value(&event.trace_context)
        .map_err(|e| DataError::Message(e.to_string()))?;
    tx.execute(Statement::new(
        "INSERT INTO forge_outbox
            (id, name, version, occurred_at_ms, actor, trace_context, payload, attempt, status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'pending')
         ON CONFLICT (id) DO NOTHING",
        vec![
            Value::String(event.id.clone()),
            Value::String(event.name.clone()),
            Value::I64(event.version as i64),
            Value::I64(event.occurred_at_ms as i64),
            match &event.actor {
                Some(a) => Value::String(a.clone()),
                None => Value::Null,
            },
            Value::Json(trace),
            Value::Json(event.payload.clone()),
            Value::I64(event.attempt as i64),
        ],
    ))
    .await?;
    Ok(())
}

/// Bridge for callers that do not already hold a transaction.
pub async fn append_event_via_pool(store: &PgOutboxStore, event: EventEnvelope) -> DataResult<()> {
    let mut tx = store.pool.begin().await.map_err(map_err)?;
    store.append_in_tx(&mut tx, &event).await?;
    tx.commit().await.map_err(map_err)?;
    Ok(())
}
