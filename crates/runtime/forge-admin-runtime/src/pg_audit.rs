//! Postgres-backed audit log (ADR-001 adapter — not Kernel).
#![cfg(feature = "postgres")]

use crate::audit::{AuditEntry, AuditFilter, AuditFuture, AuditResult, AuditSink};
use forge_data::{Executor, Statement, Transaction, Value as DataValue};
use forge_data_postgres::PgDatabase;
use serde_json::Value as JsonValue;
use sqlx::{Postgres, QueryBuilder};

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
CREATE INDEX IF NOT EXISTS forge_audit_resource_created_idx
    ON forge_audit (resource_id, created_at DESC);
CREATE INDEX IF NOT EXISTS forge_audit_action_created_idx
    ON forge_audit (action, created_at DESC);
CREATE INDEX IF NOT EXISTS forge_audit_actor_created_idx
    ON forge_audit (actor_user_id, created_at DESC);
CREATE INDEX IF NOT EXISTS forge_audit_record_created_idx
    ON forge_audit (record_id, created_at DESC);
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
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn insert_statement(entry: &AuditEntry) -> Statement {
    let tenant = forge_kernel::core::current_tenant_id();
    Statement::new(
        "INSERT INTO forge_audit
         (id, at_unix, tenant_id, actor_user_id, resource_id, record_id, action, before, after)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8::jsonb, $9::jsonb)",
        vec![
            DataValue::String(entry.id.clone()),
            DataValue::I64(entry.at_unix as i64),
            match tenant {
                Some(tenant) => DataValue::String(tenant.as_str().to_string()),
                None => DataValue::Null,
            },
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
            json_text_param(entry.before.as_ref()),
            json_text_param(entry.after.as_ref()),
        ],
    )
}

fn json_text_param(value: Option<&JsonValue>) -> DataValue {
    match value {
        Some(v) => DataValue::String(v.to_string()),
        None => DataValue::Null,
    }
}

fn push_filters(query: &mut QueryBuilder<Postgres>, filter: &AuditFilter) {
    if let Some(tenant) = forge_kernel::core::current_tenant_id() {
        query
            .push(" AND tenant_id = ")
            .push_bind(tenant.as_str().to_string());
    }
    if let Some(resource_ids) = &filter.allowed_resource_ids {
        if resource_ids.is_empty() {
            query.push(" AND FALSE");
        } else {
            query
                .push(" AND resource_id = ANY(")
                .push_bind(resource_ids)
                .push(")");
        }
    }
    if let Some(resource_id) = &filter.resource_id {
        query.push(" AND resource_id = ").push_bind(resource_id);
    }
    if let Some(record_id) = &filter.record_id {
        query.push(" AND record_id = ").push_bind(record_id);
    }
    if let Some(action) = &filter.action {
        query.push(" AND action = ").push_bind(action);
    }
    if let Some(actor_user_id) = &filter.actor_user_id {
        query.push(" AND actor_user_id = ").push_bind(actor_user_id);
    }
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

    fn query_page(
        &self,
        filter: &AuditFilter,
        offset: usize,
        limit: usize,
    ) -> AuditFuture<'_, AuditResult<(Vec<AuditEntry>, u64)>> {
        let filter = filter.clone();
        Box::pin(async move {
            let limit = limit.min(10_000) as i64;
            let offset = offset as i64;
            let mut page_query = QueryBuilder::<Postgres>::new(
                "SELECT id, at_unix, actor_user_id, resource_id, record_id, action,
                        before, after
                 FROM forge_audit
                 WHERE 1 = 1",
            );
            push_filters(&mut page_query, &filter);
            page_query
                .push(" ORDER BY created_at DESC LIMIT ")
                .push_bind(limit);
            page_query.push(" OFFSET ").push_bind(offset);

            let mut count_query = QueryBuilder::<Postgres>::new(
                "SELECT COUNT(*)::bigint FROM forge_audit WHERE 1 = 1",
            );
            push_filters(&mut count_query, &filter);

            let (rows, count) = tokio::try_join!(
                page_query
                    .build_query_as::<(
                        String,
                        i64,
                        Option<String>,
                        String,
                        Option<String>,
                        String,
                        Option<JsonValue>,
                        Option<JsonValue>,
                    )>()
                    .fetch_all(self.db.pool()),
                count_query
                    .build_query_as::<(i64,)>()
                    .fetch_one(self.db.pool())
            )
            .map_err(|e| e.to_string())?;
            let total = count.0 as u64;
            let entries = rows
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
                .collect();
            Ok((entries, total))
        })
    }

    fn list_page(&self, offset: usize, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move {
            let limit = limit.min(10_000) as i64;
            let offset = offset as i64;
            let tenant = forge_kernel::core::current_tenant_id();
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
                 WHERE ($1::text IS NULL OR tenant_id = $1)
                 ORDER BY created_at DESC
                 LIMIT $2 OFFSET $3",
            )
            .bind(tenant.as_ref().map(|tenant| tenant.as_str().to_string()))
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
            let tenant = forge_kernel::core::current_tenant_id();
            let row = sqlx::query_as::<_, (i64,)>(
                "SELECT COUNT(*)::bigint FROM forge_audit
                 WHERE ($1::text IS NULL OR tenant_id = $1)",
            )
            .bind(tenant.as_ref().map(|tenant| tenant.as_str().to_string()))
            .fetch_one(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(row.0 as u64)
        })
    }
}
