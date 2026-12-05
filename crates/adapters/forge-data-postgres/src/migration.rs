use crate::convert::map_sqlx;
use crate::pool::PgDatabase;
use forge_data::{
    AppliedMigration, DataError, DataResult, MigrationChecksum, MigrationOwner, MigrationOwnerKind,
    MigrationStore,
};
use sqlx::pool::PoolConnection;
use sqlx::Postgres;
use sqlx::Row;
use std::future::Future;
use std::pin::Pin;
use tokio::sync::Mutex;

/// Split migration SQL on semicolons for `sqlx::query` (avoids `raw_sql` + tx HRTB).
///
/// Respects single-quoted strings and PostgreSQL dollar-quotes (`$$` / `$tag$`) so
/// `DO $$ ...; ... $$;` bodies are not cut on internal semicolons.
fn split_sql_statements(sql: &str) -> Vec<&str> {
    let bytes = sql.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\'' {
                        // SQL escaped quote: ''
                        if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'$' => {
                // Dollar-quote: $tag$ ... $tag$
                let tag_start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b'$' {
                    let tag = &sql[tag_start..=i];
                    i += 1;
                    if let Some(rel) = sql[i..].find(tag) {
                        i += rel + tag.len();
                    }
                }
            }
            b';' => {
                let stmt = sql[start..i].trim();
                if !stmt.is_empty() {
                    out.push(stmt);
                }
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    let tail = sql[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

const ENSURE_CANONICAL_SQL: &str = include_str!("migration_ledger_cutover.sql");

/// Stable advisory lock key for Forge migrations (arbitrary but fixed).
const MIGRATE_LOCK_KEY: i64 = 0x466F_7267_654D_6967; // "ForgeMig"

fn map_registry_row(
    version: i64,
    owner: MigrationOwner,
    name: String,
    checksum: Option<Vec<u8>>,
    applied_at: chrono::DateTime<chrono::Utc>,
    host_version: Option<String>,
    duration_ms: Option<i64>,
) -> DataResult<AppliedMigration> {
    let checksum = match checksum {
        None => None,
        Some(bytes) => Some(MigrationChecksum::from_bytes(&bytes)?),
    };
    Ok(AppliedMigration {
        version,
        owner: Some(owner),
        name,
        checksum,
        applied_at_unix: applied_at.timestamp() as u64,
        host_version,
        duration_ms: duration_ms.map(|v| v as u64),
    })
}

async fn table_exists(pool: &sqlx::PgPool, name: &str) -> DataResult<bool> {
    let row: (bool,) = sqlx::query_as(
        "SELECT EXISTS (
            SELECT 1 FROM information_schema.tables
             WHERE table_schema = 'public' AND table_name = $1
         )",
    )
    .bind(name)
    .fetch_one(pool)
    .await
    .map_err(map_sqlx)?;
    Ok(row.0)
}

/// Convert legacy host + plugin ledgers into `forge_schema_migrations` once.
async fn run_ledger_cutover(pool: &sqlx::PgPool) -> DataResult<()> {
    sqlx::raw_sql(ENSURE_CANONICAL_SQL)
        .execute(pool)
        .await
        .map_err(map_sqlx)?;

    let mut tx = pool.begin().await.map_err(map_sqlx)?;

    type HostMigrationRow = (i64, String, Option<Vec<u8>>, chrono::DateTime<chrono::Utc>);
    type PluginMigrationRow = (
        String,
        i64,
        String,
        Option<Vec<u8>>,
        chrono::DateTime<chrono::Utc>,
    );

    if table_exists(pool, "forge_migrations").await? {
        let rows: Vec<HostMigrationRow> = sqlx::query_as(
            "SELECT version, name, checksum, applied_at
                 FROM forge_migrations
                 ORDER BY version ASC",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let host = MigrationOwner::host_admin();
        for (version, name, checksum, applied_at) in rows {
            sqlx::query(
                "INSERT INTO forge_schema_migrations
                    (owner_kind, owner_id, version, name, checksum, applied_at)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (owner_kind, owner_id, version) DO NOTHING",
            )
            .bind(host.kind.as_str())
            .bind(&host.id)
            .bind(version)
            .bind(&name)
            .bind(checksum.as_deref())
            .bind(applied_at)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }
        sqlx::query("DROP TABLE IF EXISTS forge_migrations")
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
    }

    if table_exists(pool, "forge_plugin_migrations").await? {
        let rows: Vec<PluginMigrationRow> = sqlx::query_as(
            "SELECT plugin_id, version, name, checksum, applied_at
             FROM forge_plugin_migrations
             ORDER BY plugin_id, version ASC",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        for (plugin_id, version, name, checksum, applied_at) in rows {
            let owner = MigrationOwner::from_legacy_plugin_id(&plugin_id)?;
            sqlx::query(
                "INSERT INTO forge_schema_migrations
                    (owner_kind, owner_id, version, name, checksum, applied_at)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (owner_kind, owner_id, version) DO NOTHING",
            )
            .bind(owner.kind.as_str())
            .bind(&owner.id)
            .bind(version)
            .bind(&name)
            .bind(checksum.as_deref())
            .bind(applied_at)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }
        sqlx::query("DROP TABLE IF EXISTS forge_plugin_migrations")
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
    }

    // Dev-only: collapse legacy host owner id onto the canonical forge.host namespace.
    sqlx::query(
        "UPDATE forge_schema_migrations
         SET owner_id = $1
         WHERE owner_kind = 'host' AND owner_id = 'forge.host.forge-admin'",
    )
    .bind(forge_data::HOST_LEDGER_MODULE_ID)
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx)?;

    tx.commit().await.map_err(map_sqlx)?;
    Ok(())
}

/// Postgres-backed migration store scoped to one [`MigrationOwner`].
///
/// Uses the canonical `forge_schema_migrations` ledger. On first `ensure_table`,
/// performs a one-time cutover from legacy `forge_migrations` /
/// historical plugin ledger tables when present.
pub struct PgMigrationStore {
    db: PgDatabase,
    owner: MigrationOwner,
    lock_conn: Mutex<Option<PoolConnection<Postgres>>>,
}

impl PgMigrationStore {
    pub fn new(db: PgDatabase) -> Self {
        Self::for_owner(db, MigrationOwner::host_admin())
    }

    pub fn for_owner(db: PgDatabase, owner: MigrationOwner) -> Self {
        Self {
            db,
            owner,
            lock_conn: Mutex::new(None),
        }
    }

    pub fn owner(&self) -> &MigrationOwner {
        &self.owner
    }
}

/// Distinct Module owner ids present in the canonical ledger (excludes host).
pub async fn list_applied_module_ids(db: &PgDatabase) -> DataResult<Vec<String>> {
    // Ensure cutover/backfill has run so host id remaps are visible.
    let bootstrap = PgMigrationStore::new(db.clone());
    bootstrap.ensure_table().await?;
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT DISTINCT owner_id FROM forge_schema_migrations
         WHERE owner_kind = 'module'
         ORDER BY owner_id ASC",
    )
    .fetch_all(db.pool())
    .await
    .map_err(map_sqlx)?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

/// Owned ledger helper (module / extension). Same storage as [`PgMigrationStore`].
pub type PgOwnedMigrationStore = PgMigrationStore;

impl MigrationStore for PgMigrationStore {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            run_ledger_cutover(self.db.pool()).await?;
            Ok(())
        })
    }

    fn applied_versions<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<i64>>> + Send + 'a>> {
        Box::pin(async move {
            let rows: Vec<(i64,)> = sqlx::query_as(
                "SELECT version FROM forge_schema_migrations
                 WHERE owner_kind = $1 AND owner_id = $2
                 ORDER BY version ASC",
            )
            .bind(self.owner.kind.as_str())
            .bind(&self.owner.id)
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
            let rows = sqlx::query(
                "SELECT version, name, checksum, applied_at, host_version, duration_ms
                 FROM forge_schema_migrations
                 WHERE owner_kind = $1 AND owner_id = $2
                 ORDER BY version ASC",
            )
            .bind(self.owner.kind.as_str())
            .bind(&self.owner.id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            rows.into_iter()
                .map(|row| {
                    map_registry_row(
                        row.get("version"),
                        self.owner.clone(),
                        row.get("name"),
                        row.get("checksum"),
                        row.get("applied_at"),
                        row.get("host_version"),
                        row.get("duration_ms"),
                    )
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
            let started = chrono::Utc::now();
            sqlx::query(
                "INSERT INTO forge_schema_migrations
                    (owner_kind, owner_id, version, name, checksum, applied_at, duration_ms)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(self.owner.kind.as_str())
            .bind(&self.owner.id)
            .bind(version)
            .bind(name)
            .bind(checksum.0.as_slice())
            .bind(started)
            .bind(0_i64)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            sqlx::query(
                "INSERT INTO forge_schema_migration_attempts
                    (owner_kind, owner_id, version, started_at, finished_at, outcome)
                 VALUES ($1, $2, $3, $4, $5, 'success')",
            )
            .bind(self.owner.kind.as_str())
            .bind(&self.owner.id)
            .bind(version)
            .bind(started)
            .bind(started)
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
                "SELECT checksum FROM forge_schema_migrations
                 WHERE owner_kind = $1 AND owner_id = $2 AND version = $3",
            )
            .bind(self.owner.kind.as_str())
            .bind(&self.owner.id)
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
                        "UPDATE forge_schema_migrations SET checksum = $4
                         WHERE owner_kind = $1 AND owner_id = $2 AND version = $3
                           AND checksum IS NULL",
                    )
                    .bind(self.owner.kind.as_str())
                    .bind(&self.owner.id)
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
        let owner_kind = self.owner.kind.as_str().to_string();
        let owner_id = self.owner.id.clone();
        let name = name.to_string();
        let up_sql = up_sql.to_string();
        Box::pin(async move {
            let started = chrono::Utc::now();
            let mut tx = pool.begin().await.map_err(map_sqlx)?;
            let apply = async {
                for stmt in split_sql_statements(&up_sql) {
                    sqlx::query(stmt)
                        .execute(&mut *tx)
                        .await
                        .map_err(map_sqlx)?;
                }
                let finished = chrono::Utc::now();
                let duration_ms = (finished - started).num_milliseconds().max(0);
                sqlx::query(
                    "INSERT INTO forge_schema_migrations
                        (owner_kind, owner_id, version, name, checksum, applied_at, duration_ms)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)",
                )
                .bind(&owner_kind)
                .bind(&owner_id)
                .bind(version)
                .bind(&name)
                .bind(checksum.0.as_slice())
                .bind(finished)
                .bind(duration_ms)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
                sqlx::query(
                    "INSERT INTO forge_schema_migration_attempts
                        (owner_kind, owner_id, version, started_at, finished_at, outcome)
                     VALUES ($1, $2, $3, $4, $5, 'success')",
                )
                .bind(&owner_kind)
                .bind(&owner_id)
                .bind(version)
                .bind(started)
                .bind(finished)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
                Ok::<(), DataError>(())
            }
            .await;
            match apply {
                Ok(()) => {
                    tx.commit().await.map_err(map_sqlx)?;
                    Ok(())
                }
                Err(err) => {
                    let _ = tx.rollback().await;
                    let finished = chrono::Utc::now();
                    let _ = sqlx::query(
                        "INSERT INTO forge_schema_migration_attempts
                            (owner_kind, owner_id, version, started_at, finished_at, outcome, error_summary)
                         VALUES ($1, $2, $3, $4, $5, 'failure', $6)",
                    )
                    .bind(&owner_kind)
                    .bind(&owner_id)
                    .bind(version)
                    .bind(started)
                    .bind(finished)
                    .bind(err.to_string())
                    .execute(&pool)
                    .await;
                    Err(err)
                }
            }
        })
    }

    fn acquire_migrate_lock<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            // Only the host owner takes the global migrate lock.
            if self.owner.kind != MigrationOwnerKind::Host {
                return Ok(());
            }
            let mut conn = self.db.pool().acquire().await.map_err(map_sqlx)?;
            sqlx::query("SELECT pg_advisory_lock($1)")
                .bind(MIGRATE_LOCK_KEY)
                .execute(&mut *conn)
                .await
                .map_err(map_sqlx)?;
            *self.lock_conn.lock().await = Some(conn);
            Ok(())
        })
    }

    fn release_migrate_lock<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            if self.owner.kind != MigrationOwnerKind::Host {
                return Ok(());
            }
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

#[cfg(test)]
mod split_sql_tests {
    use super::split_sql_statements;

    #[test]
    fn keeps_dollar_quoted_do_block_intact() {
        let sql = r#"
DO $$
BEGIN
  IF true THEN
    PERFORM 1;
  END IF;
END $$;
ALTER TABLE t ADD COLUMN IF NOT EXISTS x TEXT;
"#;
        let parts = split_sql_statements(sql);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts[0].starts_with("DO $$"), "{parts:?}");
        assert!(parts[0].contains("PERFORM 1;"), "{parts:?}");
        assert!(parts[1].starts_with("ALTER TABLE"), "{parts:?}");
    }
}
