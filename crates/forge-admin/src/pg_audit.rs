//! Postgres-backed audit log (ADR-001 adapter — not Kernel).
#![cfg(feature = "postgres")]

use crate::audit::{AuditEntry, AuditFuture, AuditSink};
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

impl AuditSink for PgAuditLog {
    fn append(&self, entry: AuditEntry) -> AuditFuture<'_, ()> {
        Box::pin(async move {
            let result = sqlx::query(
                "INSERT INTO forge_audit
                 (id, at_unix, actor_user_id, resource_id, record_id, action, before, after)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(&entry.id)
            .bind(entry.at_unix as i64)
            .bind(&entry.actor_user_id)
            .bind(&entry.resource_id)
            .bind(&entry.record_id)
            .bind(&entry.action)
            .bind(&entry.before)
            .bind(&entry.after)
            .execute(self.db.pool())
            .await;
            if let Err(e) = result {
                tracing::error!(error = %e, "forge_audit append failed");
            }
        })
    }

    fn list_recent(&self, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move {
            let limit = limit.min(500) as i64;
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
                 LIMIT $1",
            )
            .bind(limit)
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
                    tracing::error!(error = %e, "forge_audit list_recent failed");
                    Vec::new()
                }
            }
        })
    }
}
