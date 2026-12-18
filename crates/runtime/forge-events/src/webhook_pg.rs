//! Postgres-backed webhook delivery queue (W8-2b).

use crate::webhook::{record_failure, DeliveryState, WebhookDelivery};
use crate::webhook::{WebhookFuture, WebhookQueue};
use forge_data_postgres::PgDatabase;

/// Canonical DDL for the delivery queue (`forge_webhook_deliveries`).
///
/// Production schema comes from the host migration
/// `apps/forge-admin/server/src/database/migrations/0001_baseline.sql`;
/// [`PgWebhookStore::ensure_schema`] executes this constant only as a bootstrap
/// shortcut for scratch databases and integration tests. The `schema_parity`
/// test below fails when this DDL and the migration drift apart.
pub const WEBHOOK_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_webhook_deliveries (
    id TEXT PRIMARY KEY,
    endpoint TEXT NOT NULL,
    payload TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_unix BIGINT NOT NULL DEFAULT 0,
    state TEXT NOT NULL DEFAULT 'pending'
);
CREATE INDEX IF NOT EXISTS forge_webhook_due_idx
    ON forge_webhook_deliveries (state, next_attempt_unix);
"#;

#[derive(Clone)]
pub struct PgWebhookStore {
    db: PgDatabase,
}

impl PgWebhookStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    /// Provision the delivery queue for bootstrap and tests.
    ///
    /// Production schema comes from the versioned migration chain; this helper
    /// exists because integration tests and scratch databases must create the
    /// table without replaying migrations. It executes the same DDL the `v1`
    /// baseline carries, and `schema_parity` keeps the two in lockstep.
    pub async fn ensure_schema(&self) -> Result<(), String> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(WEBHOOK_SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Queue one delivery; `false` means the event id was already queued.
    pub async fn enqueue(&self, delivery: &WebhookDelivery) -> Result<bool, String> {
        let result = sqlx::query(
            "INSERT INTO forge_webhook_deliveries
                (id, endpoint, payload, attempts, next_attempt_unix, state)
             VALUES ($1,$2,$3,$4,$5,$6)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(&delivery.id)
        .bind(&delivery.endpoint)
        .bind(&delivery.payload)
        .bind(delivery.attempts as i32)
        .bind(delivery.next_attempt_unix as i64)
        .bind(state_text(delivery.state))
        .execute(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        Ok(result.rows_affected() == 1)
    }

    /// Deliveries that are pending and due at or before `now_unix`.
    pub async fn due(&self, now_unix: u64, limit: i64) -> Result<Vec<WebhookDelivery>, String> {
        let rows = sqlx::query(
            "SELECT id, endpoint, payload, attempts, next_attempt_unix, state
             FROM forge_webhook_deliveries
             WHERE state = 'pending' AND next_attempt_unix <= $1
             ORDER BY next_attempt_unix ASC
             LIMIT $2",
        )
        .bind(now_unix as i64)
        .bind(limit)
        .fetch_all(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        Ok(rows.into_iter().map(row_to_delivery).collect())
    }

    /// Record one failed attempt and persist the next schedule or the dead state.
    pub async fn fail(
        &self,
        id: &str,
        now_unix: u64,
        max_attempts: u32,
    ) -> Result<WebhookDelivery, String> {
        let row = sqlx::query(
            "SELECT id, endpoint, payload, attempts, next_attempt_unix, state
             FROM forge_webhook_deliveries WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("webhook delivery not found: {id}"))?;
        let mut delivery = row_to_delivery(row);
        record_failure(&mut delivery, now_unix, max_attempts)?;
        sqlx::query(
            "UPDATE forge_webhook_deliveries
             SET attempts = $2, next_attempt_unix = $3, state = $4
             WHERE id = $1",
        )
        .bind(&delivery.id)
        .bind(delivery.attempts as i32)
        .bind(delivery.next_attempt_unix as i64)
        .bind(state_text(delivery.state))
        .execute(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        Ok(delivery)
    }

    pub async fn dead_letters(&self) -> Result<Vec<WebhookDelivery>, String> {
        let rows = sqlx::query(
            "SELECT id, endpoint, payload, attempts, next_attempt_unix, state
             FROM forge_webhook_deliveries WHERE state = 'dead' ORDER BY id ASC",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        Ok(rows.into_iter().map(row_to_delivery).collect())
    }
}

fn state_text(state: DeliveryState) -> &'static str {
    match state {
        DeliveryState::Pending => "pending",
        DeliveryState::Dead => "dead",
    }
}

fn row_to_delivery(row: sqlx::postgres::PgRow) -> WebhookDelivery {
    use sqlx::Row;
    let state = match row.get::<String, _>("state").as_str() {
        "dead" => DeliveryState::Dead,
        _ => DeliveryState::Pending,
    };
    WebhookDelivery {
        id: row.get("id"),
        endpoint: row.get("endpoint"),
        payload: row.get("payload"),
        attempts: row.get::<i32, _>("attempts") as u32,
        next_attempt_unix: row.get::<i64, _>("next_attempt_unix") as u64,
        state,
    }
}

impl WebhookQueue for PgWebhookStore {
    fn due<'a>(
        &'a mut self,
        now_unix: u64,
        limit: usize,
    ) -> WebhookFuture<'a, Vec<WebhookDelivery>> {
        Box::pin(async move { PgWebhookStore::due(self, now_unix, limit as i64).await })
    }

    fn next<'a>(
        &'a mut self,
        id: &'a str,
        now_unix: u64,
        max_attempts: u32,
    ) -> WebhookFuture<'a, WebhookDelivery> {
        Box::pin(async move { PgWebhookStore::fail(self, id, now_unix, max_attempts).await })
    }

    fn complete<'a>(&'a mut self, id: &'a str) -> WebhookFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_webhook_deliveries WHERE id = $1")
                .bind(id)
                .execute(self.db.pool())
                .await
                .map_err(|error| error.to_string())?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod schema_parity {
    //! The bootstrap DDL must stay equivalent to the host migration: the
    //! migration is schema authority, the constant is only what
    //! `ensure_schema` runs for scratch databases and integration tests.
    use super::WEBHOOK_SCHEMA_SQL;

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
    fn webhook_ddl_matches_the_host_migration() {
        let constant_table = table_statements(WEBHOOK_SCHEMA_SQL, "forge_webhook_deliveries");
        assert_eq!(
            constant_table.len(),
            1,
            "bootstrap DDL must declare forge_webhook_deliveries exactly once"
        );
        assert_eq!(
            table_statements(HOST_BASELINE, "forge_webhook_deliveries"),
            constant_table,
            "host migration and runtime bootstrap DDL drifted for forge_webhook_deliveries"
        );

        let constant_indexes = index_statements(WEBHOOK_SCHEMA_SQL, "forge_webhook_deliveries");
        assert!(
            !constant_indexes.is_empty(),
            "bootstrap DDL declares no forge_webhook_deliveries index"
        );
        assert_eq!(
            index_statements(HOST_BASELINE, "forge_webhook_deliveries"),
            constant_indexes,
            "host migration and runtime bootstrap indexes drifted for forge_webhook_deliveries"
        );
    }
}
