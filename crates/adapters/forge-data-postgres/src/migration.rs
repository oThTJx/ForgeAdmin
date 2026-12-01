use crate::convert::map_sqlx;
use crate::pool::PgDatabase;
use forge_data::{
    AppliedMigration, DataError, DataResult, MigrationChecksum, MigrationStore,
};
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
    checksum BYTEA,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE forge_migrations ADD COLUMN IF NOT EXISTS checksum BYTEA;
"#;

const ENSURE_PLUGIN_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_plugin_migrations (
    plugin_id TEXT NOT NULL,
    version BIGINT NOT NULL,
    name TEXT NOT NULL,
    checksum BYTEA,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (plugin_id, version)
);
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

fn map_registry_row(
    version: i64,
    name: String,
    checksum: Option<Vec<u8>>,
    applied_at: chrono::DateTime<chrono::Utc>,
) -> DataResult<AppliedMigration> {
    let checksum = match checksum {
        None => None,
        Some(bytes) => Some(MigrationChecksum::from_bytes(&bytes)?),
    };
    Ok(AppliedMigration {
        version,
        name,
        checksum,
        applied_at_unix: applied_at.timestamp() as u64,
    })
}

impl MigrationStore for PgMigrationStore {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::raw_sql(ENSURE_SQL)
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

    fn applied_registry<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<AppliedMigration>>> + Send + 'a>> {
        Box::pin(async move {
            let rows: Vec<(i64, String, Option<Vec<u8>>, chrono::DateTime<chrono::Utc>)> =
                sqlx::query_as(
                    "SELECT version, name, checksum, applied_at
                     FROM forge_migrations
                     ORDER BY version ASC",
                )
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            rows.into_iter()
                .map(|(version, name, checksum, applied_at)| {
                    map_registry_row(version, name, checksum, applied_at)
                })
                .collect()
        })
    }

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_migrations (version, name, checksum) VALUES ($1, $2, $3)",
            )
            .bind(version)
            .bind(name)
            .bind(checksum.0.as_slice())
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn backfill_checksum<'a>(
        &'a self,
        version: i64,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let row: Option<(Option<Vec<u8>>,)> =
                sqlx::query_as("SELECT checksum FROM forge_migrations WHERE version = $1")
                    .bind(version)
                    .fetch_optional(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
            let Some((existing,)) = row else {
                return Err(DataError::NotFound);
            };
            match existing {
                Some(bytes) => {
                    let stored = MigrationChecksum::from_bytes(&bytes)?;
                    if stored != checksum {
                        return Err(DataError::ChecksumMismatch { version });
                    }
                    Ok(())
                }
                None => {
                    let updated = sqlx::query(
                        "UPDATE forge_migrations SET checksum = $2
                         WHERE version = $1 AND checksum IS NULL",
                    )
                    .bind(version)
                    .bind(checksum.0.as_slice())
                    .execute(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                    if updated.rows_affected() == 0 {
                        return Err(DataError::ChecksumMismatch { version });
                    }
                    Ok(())
                }
            }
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
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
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
            sqlx::query(
                "INSERT INTO forge_migrations (version, name, checksum) VALUES ($1, $2, $3)",
            )
            .bind(version)
            .bind(&name)
            .bind(checksum.0.as_slice())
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
            Ok(())
        })
    }
}

/// Independent plugin migration ledger (`forge_plugin_migrations`).
pub struct PgPluginMigrationStore {
    db: PgDatabase,
    plugin_id: String,
}

impl PgPluginMigrationStore {
    pub fn new(db: PgDatabase, plugin_id: impl Into<String>) -> Self {
        Self {
            db,
            plugin_id: plugin_id.into(),
        }
    }
}

impl MigrationStore for PgPluginMigrationStore {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::raw_sql(ENSURE_PLUGIN_SQL)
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
            let rows: Vec<(i64,)> = sqlx::query_as(
                "SELECT version FROM forge_plugin_migrations
                 WHERE plugin_id = $1 ORDER BY version ASC",
            )
            .bind(&self.plugin_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(rows.into_iter().map(|(v,)| v).collect())
        })
    }

    fn applied_registry<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<AppliedMigration>>> + Send + 'a>> {
        Box::pin(async move {
            let rows: Vec<(i64, String, Option<Vec<u8>>, chrono::DateTime<chrono::Utc>)> =
                sqlx::query_as(
                    "SELECT version, name, checksum, applied_at
                     FROM forge_plugin_migrations
                     WHERE plugin_id = $1
                     ORDER BY version ASC",
                )
                .bind(&self.plugin_id)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            rows.into_iter()
                .map(|(version, name, checksum, applied_at)| {
                    map_registry_row(version, name, checksum, applied_at)
                })
                .collect()
        })
    }

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_plugin_migrations (plugin_id, version, name, checksum)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(&self.plugin_id)
            .bind(version)
            .bind(name)
            .bind(checksum.0.as_slice())
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn backfill_checksum<'a>(
        &'a self,
        version: i64,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let row: Option<(Option<Vec<u8>>,)> = sqlx::query_as(
                "SELECT checksum FROM forge_plugin_migrations
                 WHERE plugin_id = $1 AND version = $2",
            )
            .bind(&self.plugin_id)
            .bind(version)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let Some((existing,)) = row else {
                return Err(DataError::NotFound);
            };
            match existing {
                Some(bytes) => {
                    let stored = MigrationChecksum::from_bytes(&bytes)?;
                    if stored != checksum {
                        return Err(DataError::ChecksumMismatch { version });
                    }
                    Ok(())
                }
                None => {
                    let updated = sqlx::query(
                        "UPDATE forge_plugin_migrations SET checksum = $3
                         WHERE plugin_id = $1 AND version = $2 AND checksum IS NULL",
                    )
                    .bind(&self.plugin_id)
                    .bind(version)
                    .bind(checksum.0.as_slice())
                    .execute(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                    if updated.rows_affected() == 0 {
                        return Err(DataError::ChecksumMismatch { version });
                    }
                    Ok(())
                }
            }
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
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        let pool = self.db.pool().clone();
        let plugin_id = self.plugin_id.clone();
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
            sqlx::query(
                "INSERT INTO forge_plugin_migrations (plugin_id, version, name, checksum)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(&plugin_id)
            .bind(version)
            .bind(&name)
            .bind(checksum.0.as_slice())
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;
            Ok(())
        })
    }
}
