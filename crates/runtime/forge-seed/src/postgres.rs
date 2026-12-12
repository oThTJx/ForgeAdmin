//! Postgres seed ledger + transaction-scoped advisory lock.
#![cfg(feature = "postgres")]

use crate::error::{SeedError, SeedResult};
use crate::runner::{SeedFuture, SeedLedger};
use forge_data_postgres::PgDatabase;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_seed_history (
    seed_id TEXT PRIMARY KEY,
    version BIGINT NOT NULL,
    checksum TEXT NOT NULL,
    applied_at_unix BIGINT NOT NULL
);
"#;

/// Default advisory lock key for product seed runs.
pub const DEFAULT_SEED_LOCK_KEY: i64 = 0x666F_7267_655F_7365; // "forge_se"

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Clone)]
pub struct PgSeedStore {
    db: PgDatabase,
}

impl PgSeedStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub fn database(&self) -> &PgDatabase {
        &self.db
    }

    pub async fn ensure_schema(&self) -> SeedResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(|e| SeedError::Ledger(e.to_string()))?;
        Ok(())
    }

    /// Remove a ledger row (test / operator repair helper).
    pub async fn delete(&self, id: &str) -> SeedResult<()> {
        sqlx::query("DELETE FROM forge_seed_history WHERE seed_id = $1")
            .bind(id)
            .execute(self.db.pool())
            .await
            .map_err(|e| SeedError::Ledger(e.to_string()))?;
        Ok(())
    }

    /// Hold `pg_advisory_xact_lock` for the duration of `work`.
    ///
    /// Seed body writes that use other pool connections are serialized only for
    /// the locked critical section; they are not part of this transaction.
    pub async fn run_locked<T, F>(&self, lock_key: i64, work: F) -> SeedResult<T>
    where
        F: for<'a> AsyncFnOnce(&'a PgDatabase) -> SeedResult<T>,
    {
        let mut tx = self
            .db
            .pool()
            .begin()
            .await
            .map_err(|e| SeedError::Ledger(e.to_string()))?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(lock_key)
            .execute(&mut *tx)
            .await
            .map_err(|e| SeedError::Ledger(e.to_string()))?;

        let result = work(&self.db).await;
        match result {
            Ok(value) => {
                tx.commit()
                    .await
                    .map_err(|e| SeedError::Ledger(e.to_string()))?;
                Ok(value)
            }
            Err(err) => {
                // Drop rolls back and releases the xact advisory lock.
                drop(tx);
                Err(err)
            }
        }
    }
}

impl SeedLedger for PgSeedStore {
    fn get(&self, id: &str) -> SeedFuture<'_, Option<(u64, String)>> {
        let id = id.to_string();
        Box::pin(async move {
            let row: Option<(i64, String)> = sqlx::query_as(
                "SELECT version, checksum FROM forge_seed_history WHERE seed_id = $1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(|e| SeedError::Ledger(e.to_string()))?;
            Ok(row.map(|(v, c)| (v as u64, c)))
        })
    }

    fn record(&self, id: &str, version: u64, checksum: &str) -> SeedFuture<'_, ()> {
        let id = id.to_string();
        let checksum = checksum.to_string();
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_seed_history (seed_id, version, checksum, applied_at_unix)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (seed_id) DO UPDATE SET
                    version = EXCLUDED.version,
                    checksum = EXCLUDED.checksum,
                    applied_at_unix = EXCLUDED.applied_at_unix",
            )
            .bind(&id)
            .bind(version as i64)
            .bind(&checksum)
            .bind(now_unix())
            .execute(self.db.pool())
            .await
            .map_err(|e| SeedError::Ledger(e.to_string()))?;
            Ok(())
        })
    }
}
