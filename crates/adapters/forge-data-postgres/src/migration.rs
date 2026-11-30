use crate::convert::map_sqlx;
use crate::pool::PgDatabase;
use forge_data::{DataResult, MigrationStore};
use sqlx::pool::PoolConnection;
use sqlx::Postgres;
use std::future::Future;
use std::pin::Pin;
use tokio::sync::Mutex;

/// Split migration SQL on semicolons for `sqlx::query` (avoids `raw_sql` + tx HRTB).
fn split_sql_statements(sql: &str) -> Vec<&str> {
    sql.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

const ENSURE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_migrations (
    version BIGINT PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
)
"#;

/// Stable advisory lock key for Forge migrations (arbitrary but fixed).
const MIGRATE_LOCK_KEY: i64 = 0x466F_7267_654D_6967; // "ForgeMig"

/// Postgres-backed migration store (ADR-012).
///
/// Session advisory locks are held on a dedicated [`PoolConnection`] for the
/// whole critical section so lock/unlock cannot land on different pool slots.
pub struct PgMigrationStore {
    db: PgDatabase,
    lock_conn: Mutex<Option<PoolConnection<Postgres>>>,
}

impl PgMigrationStore {
    pub fn new(db: PgDatabase) -> Self {
        Self {
            db,
            lock_conn: Mutex::new(None),
        }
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

    fn apply_migration<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        up_sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        // Own the SQL so the future is `'static` enough for sqlx + `Box::pin`.
        // Multi-instance safety still comes from `pg_advisory_lock` in Migrator::up.
        // We attempt a transaction; if the driver rejects mid-DDL, the lock still
        // prevents a second migrator from racing the version table.
        let pool = self.db.pool().clone();
        let name = name.to_string();
        let up_sql = up_sql.to_string();
        Box::pin(async move {
            let mut tx = pool.begin().await.map_err(map_sqlx)?;
            for stmt in split_sql_statements(&up_sql) {
                sqlx::query(stmt)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_sqlx)?;
            }
            sqlx::query("INSERT INTO forge_migrations (version, name) VALUES ($1, $2)")
                .bind(version)
                .bind(&name)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn acquire_migrate_lock<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let mut guard = self.lock_conn.lock().await;
            if guard.is_some() {
                return Ok(());
            }
            let mut conn = self.db.pool().acquire().await.map_err(map_sqlx)?;
            sqlx::query("SELECT pg_advisory_lock($1)")
                .bind(MIGRATE_LOCK_KEY)
                .execute(&mut *conn)
                .await
                .map_err(map_sqlx)?;
            *guard = Some(conn);
            Ok(())
        })
    }

    fn release_migrate_lock<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let mut guard = self.lock_conn.lock().await;
            let Some(mut conn) = guard.take() else {
                return Ok(());
            };
            sqlx::query("SELECT pg_advisory_unlock($1)")
                .bind(MIGRATE_LOCK_KEY)
                .execute(&mut *conn)
                .await
                .map_err(map_sqlx)?;
            // Dropping `conn` returns it to the pool after unlock.
            Ok(())
        })
    }
}
