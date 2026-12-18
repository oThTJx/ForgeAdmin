//! PostgreSQL transactional outbox store.

use crate::pool::PgDatabase;
use forge_contracts::capability::TenantScope;
use forge_contracts::events::EventEnvelope;
use forge_data::{DataError, DataResult, Statement, Transaction, Value};
use serde_json::Value as JsonValue;

/// Default claim lease used when reclaiming outbox rows.
pub const DEFAULT_CLAIM_LEASE_SECS: i64 = 60;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_outbox (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    version INT NOT NULL,
    occurred_at_ms BIGINT NOT NULL,
    tenant_scope TEXT NOT NULL,
    tenant_id TEXT,
    tenant_product_id TEXT,
    actor TEXT,
    trace_context JSONB NOT NULL DEFAULT '{}'::jsonb,
    payload JSONB NOT NULL,
    attempt INT NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'pending',
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    published_at TIMESTAMPTZ,
    claimed_at TIMESTAMPTZ,
    claim_expires_at TIMESTAMPTZ,
    CONSTRAINT forge_outbox_tenant_scope_check CHECK (
        (tenant_scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
        OR (tenant_scope = 'global' AND tenant_id IS NULL AND tenant_product_id IS NULL)
    )
);
CREATE INDEX IF NOT EXISTS forge_outbox_claim_idx
    ON forge_outbox (created_at)
    WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS forge_outbox_claim_expire_idx
    ON forge_outbox (claim_expires_at)
    WHERE status = 'claimed';
CREATE INDEX IF NOT EXISTS forge_outbox_tenant_idx
    ON forge_outbox (tenant_id)
    WHERE tenant_id IS NOT NULL;
"#;

/// Outbox `(tenant_scope, tenant_id)` columns for a tenant boundary.
///
/// `Tenant(..)` stores a real non-empty id; `Global` stores `NULL`.
fn tenant_columns(scope: &TenantScope) -> (&'static str, Option<String>) {
    match scope {
        TenantScope::Tenant(id) => ("tenant", Some(id.as_str().to_string())),
        TenantScope::Global => ("global", None),
    }
}

/// Rebuild the tenant boundary from the stored columns (fail closed).
fn tenant_from_columns(scope: &str, tenant_id: Option<String>) -> DataResult<TenantScope> {
    match (scope, tenant_id) {
        ("tenant", Some(id)) => TenantScope::from_raw(Some(id.as_str()))
            .map_err(|e| DataError::Message(format!("invalid forge_outbox tenant_id: {e}"))),
        ("global", None) => Ok(TenantScope::Global),
        (scope, tenant_id) => Err(DataError::Message(format!(
            "invalid forge_outbox tenant scope {scope} (tenant_id present: {})",
            tenant_id.is_some()
        ))),
    }
}

fn map_err(err: sqlx::Error) -> DataError {
    DataError::Message(err.to_string())
}

/// Appends [`EventEnvelope`] rows inside a Postgres transaction / pool.
#[derive(Clone)]
pub struct PgOutboxStore {
    db: PgDatabase,
}

impl PgOutboxStore {
    pub fn new(db: &PgDatabase) -> Self {
        Self { db: db.clone() }
    }

    pub async fn ensure_schema(&self) -> DataResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(map_err)?;
        Ok(())
    }

    pub async fn append_in_tx(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        event: &EventEnvelope,
    ) -> DataResult<()> {
        append_event_sqlx(tx, event).await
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
        let mut tx = self.db.pool().begin().await.map_err(map_err)?;
        let rows = sqlx::query_as::<
            _,
            (
                String,
                String,
                i32,
                i64,
                String,
                Option<String>,
                Option<String>,
                JsonValue,
                JsonValue,
                i32,
                Option<String>,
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
             RETURNING o.id, o.name, o.version, o.occurred_at_ms,
                       o.tenant_scope, o.tenant_id,
                       o.actor, o.trace_context, o.payload, o.attempt,
                       o.tenant_product_id",
        )
        .bind(limit as i64)
        .bind(lease_secs as f64)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        tx.commit().await.map_err(map_err)?;

        rows.into_iter()
            .map(
                |(
                    id,
                    name,
                    version,
                    occurred_at_ms,
                    tenant_scope,
                    tenant_id,
                    actor,
                    trace_context,
                    payload,
                    attempt,
                    tenant_product_id,
                )| {
                    let trace = serde_json::from_value(trace_context).unwrap_or_default();
                    Ok(EventEnvelope {
                        id,
                        name,
                        version: version as u32,
                        occurred_at_ms: occurred_at_ms as u64,
                        tenant: tenant_from_columns(&tenant_scope, tenant_id)?,
                        tenant_product_id,
                        actor,
                        trace_context: trace,
                        payload,
                        attempt: attempt as u32,
                    })
                },
            )
            .collect()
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
        .execute(self.db.pool())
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
        .execute(self.db.pool())
        .await
        .map_err(map_err)?;
        Ok(())
    }
}

/// Append an outbox row inside a raw sqlx Postgres connection / transaction.
///
/// Single SQL path for mall, payment, and host outbox writers. Always stamps
/// `tenant_scope` / `tenant_id` (ADR-031). Idempotent via `ON CONFLICT DO NOTHING`.
pub async fn append_event_sqlx(
    conn: &mut sqlx::PgConnection,
    event: &EventEnvelope,
) -> DataResult<()> {
    let trace = serde_json::to_value(&event.trace_context)
        .map_err(|e| DataError::Message(e.to_string()))?;
    let (tenant_scope, tenant_id) = tenant_columns(&event.tenant);
    sqlx::query(
        "INSERT INTO forge_outbox
            (id, name, version, occurred_at_ms, tenant_scope, tenant_id, tenant_product_id,
             actor, trace_context, payload, attempt, status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'pending')
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(&event.id)
    .bind(&event.name)
    .bind(event.version as i32)
    .bind(event.occurred_at_ms as i64)
    .bind(tenant_scope)
    .bind(tenant_id)
    .bind(&event.tenant_product_id)
    .bind(&event.actor)
    .bind(trace)
    .bind(&event.payload)
    .bind(event.attempt as i32)
    .execute(&mut *conn)
    .await
    .map_err(map_err)?;
    Ok(())
}

/// Append an outbox row through a generic [`Transaction`] (same UoW as business writes).
pub async fn append_event_in(tx: &dyn Transaction, event: &EventEnvelope) -> DataResult<()> {
    let trace = serde_json::to_value(&event.trace_context)
        .map_err(|e| DataError::Message(e.to_string()))?;
    let (tenant_scope, tenant_id) = tenant_columns(&event.tenant);
    tx.execute(Statement::new(
        "INSERT INTO forge_outbox
            (id, name, version, occurred_at_ms, tenant_scope, tenant_id, tenant_product_id,
             actor, trace_context, payload, attempt, status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'pending')
         ON CONFLICT (id) DO NOTHING",
        vec![
            Value::String(event.id.clone()),
            Value::String(event.name.clone()),
            Value::I64(event.version as i64),
            Value::I64(event.occurred_at_ms as i64),
            Value::String(tenant_scope.to_string()),
            tenant_id.map(Value::String).unwrap_or(Value::Null),
            event
                .tenant_product_id
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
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
    let mut tx = store.db.pool().begin().await.map_err(map_err)?;
    store.append_in_tx(&mut tx, &event).await?;
    tx.commit().await.map_err(map_err)?;
    Ok(())
}
