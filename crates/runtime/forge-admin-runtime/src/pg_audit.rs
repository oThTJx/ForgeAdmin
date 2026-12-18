//! Postgres-backed audit log (ADR-001 adapter — not Kernel).
#![cfg(feature = "postgres")]

use crate::audit::{AuditDataScope, AuditEntry, AuditFilter, AuditFuture, AuditResult, AuditSink};
use forge_data::{Executor, Statement, Transaction, Value as DataValue};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::{current_tenant, TenantContext};
use serde_json::Value as JsonValue;
use sqlx::{Postgres, QueryBuilder};

/// Canonical DDL for the hot audit table (`forge_audit`).
///
/// Production schema comes from the host migration
/// `apps/forge-admin/server/src/database/migrations/0001_baseline.sql`;
/// [`PgAuditLog::ensure_schema`] executes this constant only as a bootstrap
/// shortcut for scratch databases and integration tests. The `schema_parity`
/// test below fails when this DDL and the migration drift apart.
pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_audit (
    id TEXT PRIMARY KEY,
    at_unix BIGINT NOT NULL,
    data_scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    actor_user_id TEXT,
    resource_id TEXT NOT NULL,
    record_id TEXT,
    action TEXT NOT NULL,
    before JSONB,
    after JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT forge_audit_data_scope_check CHECK (data_scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_audit_tenant_nonempty CHECK (tenant_id IS NULL OR tenant_id <> ''),
    CONSTRAINT forge_audit_scope_tenant_ck CHECK (
        (data_scope = 'deployment' AND tenant_id IS NULL)
        OR (data_scope = 'tenant' AND tenant_id IS NOT NULL)
    )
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
CREATE INDEX IF NOT EXISTS forge_audit_scope_tenant_idx
    ON forge_audit (data_scope, tenant_id, created_at DESC);
"#;

/// Canonical DDL for the archive table (`forge_audit_archive`).
///
/// Production schema authority is the host migration, which carries the same
/// statements; [`PgAuditLog::ensure_schema`] executes this constant only for
/// bootstrap and integration tests. The `schema_parity` test below fails when
/// the two drift apart.
pub const AUDIT_ARCHIVE_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_audit_archive (
    id TEXT PRIMARY KEY,
    at_unix BIGINT NOT NULL,
    data_scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    actor_user_id TEXT,
    resource_id TEXT NOT NULL,
    record_id TEXT,
    action TEXT NOT NULL,
    before JSONB,
    after JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS forge_audit_archive_created_idx
    ON forge_audit_archive (created_at DESC);
"#;

#[derive(Clone)]
pub struct PgAuditLog {
    db: PgDatabase,
}

impl PgAuditLog {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    /// Provision both audit tables for bootstrap and tests.
    ///
    /// Production schema comes from the versioned migration chain; this helper
    /// exists because integration tests and scratch databases must create the
    /// tables without replaying migrations. It executes the same DDL the `v1`
    /// baseline carries, and `schema_parity` keeps the two in lockstep.
    pub async fn ensure_schema(&self) -> Result<(), String> {
        for script in [SCHEMA_SQL, AUDIT_ARCHIVE_SCHEMA_SQL] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(script))
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Move audit rows older than `cutoff_unix` into `forge_audit_archive` and
    /// delete them from the hot table in one statement. Replaying is a no-op
    /// because the rows are already gone.
    pub async fn archive_before(&self, cutoff_unix: u64) -> Result<u64, String> {
        let result = sqlx::query(
            "WITH moved AS (
                 DELETE FROM forge_audit WHERE at_unix < $1
                 RETURNING id, at_unix, data_scope, tenant_id, actor_user_id,
                           resource_id, record_id, action, before, after, created_at
             )
             INSERT INTO forge_audit_archive
                 (id, at_unix, data_scope, tenant_id, actor_user_id, resource_id,
                  record_id, action, before, after, created_at)
             SELECT id, at_unix, data_scope, tenant_id, actor_user_id, resource_id,
                    record_id, action, before, after, created_at
             FROM moved",
        )
        .bind(cutoff_unix as i64)
        .execute(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(result.rows_affected())
    }
}

fn insert_statement(entry: &AuditEntry) -> Statement {
    Statement::new(
        "INSERT INTO forge_audit
         (id, at_unix, data_scope, tenant_id, actor_user_id, resource_id, record_id, action, before, after)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9::jsonb, $10::jsonb)",
        vec![
            DataValue::String(entry.id.clone()),
            DataValue::I64(entry.at_unix as i64),
            DataValue::String(entry.data_scope.as_str().to_string()),
            match &entry.tenant_id {
                Some(s) => DataValue::String(s.clone()),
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
    // Dual-shell: explicit filter wins; otherwise stamp from TenantContext.
    // Control / missing context → deployment only (never leak tenant rows).
    let (scope, tenant_id) = match (&filter.data_scope, &filter.tenant_id) {
        (Some(scope), tenant) => (*scope, tenant.clone()),
        (None, _) => match current_tenant() {
            Some(TenantContext::Tenant(id)) => {
                (AuditDataScope::Tenant, Some(id.as_str().to_string()))
            }
            Some(TenantContext::Global) | None => (AuditDataScope::Deployment, None),
        },
    };
    query
        .push(" AND data_scope = ")
        .push_bind(scope.as_str().to_string());
    match scope {
        AuditDataScope::Deployment => {
            query.push(" AND tenant_id IS NULL");
        }
        AuditDataScope::Tenant => match tenant_id {
            Some(tenant) => {
                query.push(" AND tenant_id = ").push_bind(tenant);
            }
            None => {
                query.push(" AND FALSE");
            }
        },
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

type AuditRow = (
    String,
    i64,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
    String,
    Option<JsonValue>,
    Option<JsonValue>,
);

fn map_row(
    (
        id,
        at_unix,
        data_scope,
        tenant_id,
        actor_user_id,
        resource_id,
        record_id,
        action,
        before,
        after,
    ): AuditRow,
) -> AuditEntry {
    AuditEntry {
        id,
        at_unix: at_unix as u64,
        actor_user_id,
        resource_id,
        record_id,
        action,
        before,
        after,
        data_scope: AuditDataScope::parse_or_tenant(&data_scope),
        tenant_id,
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
                "SELECT id, at_unix, data_scope, tenant_id, actor_user_id, resource_id, record_id,
                        action, before, after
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
                    .build_query_as::<AuditRow>()
                    .fetch_all(self.db.pool()),
                count_query
                    .build_query_as::<(i64,)>()
                    .fetch_one(self.db.pool())
            )
            .map_err(|e| e.to_string())?;
            let total = count.0 as u64;
            let entries = rows.into_iter().map(map_row).collect();
            Ok((entries, total))
        })
    }

    fn list_page(&self, offset: usize, limit: usize) -> AuditFuture<'_, Vec<AuditEntry>> {
        Box::pin(async move {
            match self
                .query_page(&AuditFilter::default(), offset, limit)
                .await
            {
                Ok((rows, _)) => rows,
                Err(e) => {
                    tracing::error!(error = %e, "forge_audit list_page failed");
                    Vec::new()
                }
            }
        })
    }

    fn count_all(&self) -> AuditFuture<'_, AuditResult<u64>> {
        Box::pin(async move {
            let (_, total) = self.query_page(&AuditFilter::default(), 0, 1).await?;
            Ok(total)
        })
    }
}

#[cfg(test)]
mod schema_parity {
    //! The bootstrap DDL must stay equivalent to the host migration: the
    //! migration is schema authority, the constant is only what
    //! `ensure_schema` runs for scratch databases and integration tests.
    use super::AUDIT_ARCHIVE_SCHEMA_SQL;

    const HOST_BASELINE: &str = include_str!(
        "../../../../apps/forge-admin/server/src/database/migrations/0001_baseline.sql"
    );

    /// Statements of a compact DDL script, SQL comments removed.
    fn statements(script: &str) -> Vec<String> {
        let without_comments: String = script
            .lines()
            .filter(|line| !line.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n");
        without_comments
            .split(';')
            .map(normalize)
            .filter(|statement| !statement.is_empty())
            .collect()
    }

    /// Case, formatting, schema qualification and `IF NOT EXISTS` are
    /// formatting; column types, order, defaults, constraints and index keys
    /// are not.
    fn normalize(statement: &str) -> String {
        let mut text = statement.to_lowercase();
        for (from, to) in [
            ("public.", ""),
            ("if not exists", ""),
            ("using btree", ""),
            ("::text", ""),
            ("timestamp with time zone", "timestamptz"),
        ] {
            text = text.replace(from, to);
        }
        text.replace('(', " ( ")
            .replace(')', " ) ")
            .replace(',', " , ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn table_statements(script: &str, table: &str) -> Vec<String> {
        let prefix = format!("create table {table} ");
        statements(script)
            .into_iter()
            .filter(|statement| statement.starts_with(&prefix))
            .collect()
    }

    fn index_statements(script: &str, table: &str) -> Vec<String> {
        let target = format!(" on {table} (");
        statements(script)
            .into_iter()
            .filter(|statement| {
                statement.starts_with("create index ") && statement.contains(&target)
            })
            .collect()
    }

    #[test]
    fn archive_ddl_matches_the_host_migration() {
        let constant_table = table_statements(AUDIT_ARCHIVE_SCHEMA_SQL, "forge_audit_archive");
        assert_eq!(
            constant_table.len(),
            1,
            "bootstrap DDL must declare forge_audit_archive exactly once"
        );
        assert_eq!(
            table_statements(HOST_BASELINE, "forge_audit_archive"),
            constant_table,
            "host migration and runtime bootstrap DDL drifted for forge_audit_archive"
        );

        let constant_indexes = index_statements(AUDIT_ARCHIVE_SCHEMA_SQL, "forge_audit_archive");
        assert!(
            !constant_indexes.is_empty(),
            "bootstrap DDL declares no forge_audit_archive index"
        );
        assert_eq!(
            index_statements(HOST_BASELINE, "forge_audit_archive"),
            constant_indexes,
            "host migration and runtime bootstrap indexes drifted for forge_audit_archive"
        );
    }
}
