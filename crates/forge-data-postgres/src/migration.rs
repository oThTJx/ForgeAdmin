use crate::convert::map_sqlx;
use crate::pool::PgDatabase;
use forge_data::{DataResult, MigrationStore};
use std::future::Future;
use std::pin::Pin;

const ENSURE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_migrations (
    version BIGINT PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
)
"#;

/// Postgres-backed migration store (ADR-012).
pub struct PgMigrationStore {
    db: PgDatabase,
}

impl PgMigrationStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

impl MigrationStore for PgMigrationStore {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::query(ENSURE_SQL)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn applied_versions<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<i64>>> + Send + 'a>> {
        Box::pin(async move {
            let rows: Vec<(i64,)> =
                sqlx::query_as("SELECT version FROM forge_migrations ORDER BY version ASC")
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
            Ok(rows.into_iter().map(|(v,)| v).collect())
        })
    }

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::query("INSERT INTO forge_migrations (version, name) VALUES ($1, $2)")
                .bind(version)
                .bind(name)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn execute_sql<'a>(
        &'a self,
        sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::raw_sql(sql)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            Ok(())
        })
    }
}
