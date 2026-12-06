//! Postgres-backed audit log (ADR-001 adapter — not Kernel).
#![cfg(feature = "postgres")]

use crate::audit::{AuditEntry, AuditFuture, AuditResult, AuditSink};
use forge_data::{Executor, Statement, Transaction, Value as DataValue};
use forge_data_postgres::PgDatabase;
use serde_json::Value as JsonValue;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_audit (
    id TEXT PRIMARY KEY,
    at_unix BIGINT NOT NULL,
    actor_user_id TEXT,
    resource_id TEXT NOT NULL,
    record_id TEXT,
    action TEXT NOT NULL,
    before JSONB,
    after JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS forge_audit_created_idx ON forge_audit (created_at DESC);
"#;

#[derive(Clone)]
pub struct PgAuditLog {
    db: PgDatabase,
}

impl PgAuditLog {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> Result<(), String> {
        sqlx::raw_sql(SCHEMA_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn insert_statement(entry: &AuditEntry) -> Statement {
    Statement::new(
        "INSERT INTO forge_audit
         (id, at_unix, actor_user_id, resource_id, record_id, action, before, after)
         VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb, $8::jsonb)",
        vec![
            DataValue::String(entry.id.clone()),
            DataValue::I64(entry.at_unix as i64),
            match &entry.actor_user_id {
                Some(s) => DataValue::String(s.clone()),
                None => DataValue::Null,
            },
            DataValue::String(entry.resource_id.clone()),
            match &entry.record_id {
                Some(s) => DataValue::String(s.clone()),
                None => DataValue::Null,
            },
            DataValue::String(entry.action.clone()),
            match &entry.before {
                Some(v) => DataValue::Json(v.clone()),
                None => DataValue::Null,
            },
            match &entry.after {
                Some(v) => DataValue::Json(v.clone()),
                None => DataValue::Null,
            },
        ],
    )
}

impl AuditSink for PgAuditLog {
    fn append(&self, entry: AuditEntry) -> AuditFuture<'_, AuditResult<()>> {
        Box::pin(async move {
            self.db
                .execute(insert_statement(&entry))
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    fn append_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        entry: AuditEntry,
    ) -> AuditFuture<'a, AuditResult<()>> {
        Box::pin(async move {
            tx.execute(insert_statement(&entry))
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }

    fn list_recent(&self, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move { self.list_page(0, limit.min(10_000)).await })
    }

    fn list_page(&self, offset: usize, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move {
            let limit = limit.min(10_000) as i64;
            let offset = offset as i64;
            let rows = sqlx::query_as::<
                _,
                (
                    String,
                    i64,
                    Option<String>,
                    String,
                    Option<String>,
                    String,
                    Option<JsonValue>,
                    Option<JsonValue>,
                ),
            >(
                "SELECT id, at_unix, actor_user_id, resource_id, record_id, action, before, after
                 FROM forge_audit
                 ORDER BY created_at DESC
                 LIMIT $1 OFFSET $2",
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db.pool())
            .await;

            match rows {
                Ok(rows) => rows
                    .into_iter()
                    .map(
                        |(
                            id,
                            at_unix,
                            actor_user_id,
                            resource_id,
                            record_id,
                            action,
                            before,
                            after,
                        )| {
                            AuditEntry {
                                id,
                                at_unix: at_unix as u64,
                                actor_user_id,
                                resource_id,
                                record_id,
                                action,
                                before,
                                after,
                            }
                        },
                    )
                    .collect(),
                Err(e) => {
                    tracing::error!(error = %e, "forge_audit list_page failed");
                    Vec::new()
                }
            }
        })
    }

    fn count_all(&self) -> AuditFuture<'_, AuditResult<u64>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, (i64,)>("SELECT COUNT(*)::bigint FROM forge_audit")
                .fetch_one(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            Ok(row.0 as u64)
        })
    }
}
