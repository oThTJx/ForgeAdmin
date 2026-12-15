use crate::convert::map_sqlx;
use crate::pool::PgDatabase;
use forge_data::{
    AppliedMigration, DataError, DataResult, MigrationChecksum, MigrationOwner, MigrationStore,
};
use sqlx::pool::PoolConnection;
use sqlx::Postgres;
use sqlx::Row;
use std::future::Future;
use std::pin::Pin;
use time::OffsetDateTime;
use tokio::sync::Mutex;

/// Split migration SQL on semicolons for `sqlx::query` (avoids `raw_sql` + tx HRTB).
///
/// Respects single-quoted strings, `--` line comments, `/* */` block comments and
/// PostgreSQL dollar-quotes (`$$` / `$tag$`) so semicolons inside those are not cut.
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
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            b'$' => {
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

const LEDGER_SQL: &str = include_str!("migration_ledger.sql");

/// Stable advisory lock key for Forge migrations (arbitrary but fixed).
const MIGRATE_LOCK_KEY: i64 = 0x466F_7267_654D_6967; // "ForgeMig"

fn map_registry_row(
    version: i64,
    owner: MigrationOwner,
    name: String,
    checksum: Vec<u8>,
    applied_at: OffsetDateTime,
    duration_ms: i64,
) -> DataResult<AppliedMigration> {
    Ok(AppliedMigration {
        version,
        owner,
        name,
        checksum: MigrationChecksum::from_bytes(&checksum)?,
        applied_at_unix: applied_at.unix_timestamp() as u64,
        duration_ms: duration_ms.max(0) as u64,
    })
}

async fn ensure_ledger(pool: &sqlx::PgPool) -> DataResult<()> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(LEDGER_SQL))
        .execute(pool)
        .await
        .map_err(map_sqlx)?;
    Ok(())
}

async fn record_failed_attempt(
    pool: &sqlx::PgPool,
    owner_kind: &str,
    owner_id: &str,
    version: i64,
    started: OffsetDateTime,
    err: &DataError,
) {
    let finished = OffsetDateTime::now_utc();
    let _ = sqlx::query(
        "INSERT INTO forge_schema_migration_attempts
            (owner_kind, owner_id, version, started_at, finished_at, outcome, error_summary)
         VALUES ($1, $2, $3, $4, $5, 'failure', $6)",
    )
    .bind(owner_kind)
    .bind(owner_id)
    .bind(version)
    .bind(started)
    .bind(finished)
    .bind(err.to_string())
    .execute(pool)
    .await;
}

/// Serializes host + module migrations across processes.
///
/// The guard holds one pooled session with `pg_advisory_lock`; call
/// [`MigrateLockGuard::release`] on every path.
pub struct MigrateLockGuard {
    conn: Option<PoolConnection<Postgres>>,
}

impl MigrateLockGuard {
    pub async fn release(mut self) -> DataResult<()> {
        if let Some(mut conn) = self.conn.take() {
            sqlx::query("SELECT pg_advisory_unlock($1)")
                .bind(MIGRATE_LOCK_KEY)
                .execute(&mut *conn)
                .await
                .map_err(map_sqlx)?;
        }
        Ok(())
    }
}

pub async fn acquire_global_migrate_lock(db: &PgDatabase) -> DataResult<MigrateLockGuard> {
    let mut conn = db.pool().acquire().await.map_err(map_sqlx)?;
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(MIGRATE_LOCK_KEY)
        .execute(&mut *conn)
        .await
        .map_err(map_sqlx)?;
    Ok(MigrateLockGuard { conn: Some(conn) })
}

/// Postgres-backed migration store scoped to one [`MigrationOwner`].
pub struct PgMigrationStore {
    db: PgDatabase,
    owner: MigrationOwner,
    lock_conn: Mutex<Option<PoolConnection<Postgres>>>,
}

impl PgMigrationStore {
    pub fn new(db: PgDatabase) -> Self {
        Self::for_owner(db, MigrationOwner::host_ledger())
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
    ensure_ledger(db.pool()).await?;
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

impl MigrationStore for PgMigrationStore {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move { ensure_ledger(self.db.pool()).await })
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
            Ok(rows.into_iter().map(|(version,)| version).collect())
        })
    }

    fn applied_registry<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<AppliedMigration>>> + Send + 'a>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT version, name, checksum, applied_at, duration_ms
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
            let started = OffsetDateTime::now_utc();
            sqlx::query(
                "INSERT INTO forge_schema_migrations
                    (owner_kind, owner_id, version, name, checksum, applied_at, duration_ms)
                 VALUES ($1, $2, $3, $4, $5, $6, 0)",
            )
            .bind(self.owner.kind.as_str())
            .bind(&self.owner.id)
            .bind(version)
            .bind(name)
            .bind(checksum.0.as_slice())
            .bind(started)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            sqlx::query(
                "INSERT INTO forge_schema_migration_attempts
                    (owner_kind, owner_id, version, started_at, finished_at, outcome)
                 VALUES ($1, $2, $3, $4, $4, 'success')",
            )
            .bind(self.owner.kind.as_str())
            .bind(&self.owner.id)
            .bind(version)
            .bind(started)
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
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            Ok(())
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_migration<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        up_sql: &'a str,
        checksum: MigrationChecksum,
        transactional: bool,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        let pool = self.db.pool().clone();
        let owner_kind = self.owner.kind.as_str().to_string();
        let owner_id = self.owner.id.clone();
        let name = name.to_string();
        let up_sql = up_sql.to_string();
        Box::pin(async move {
            let started = OffsetDateTime::now_utc();
            if transactional {
                let mut tx = pool.begin().await.map_err(map_sqlx)?;
                let apply = async {
                    for stmt in split_sql_statements(&up_sql) {
                        sqlx::query(sqlx::AssertSqlSafe(stmt.to_owned()))
                            .execute(&mut *tx)
                            .await
                            .map_err(map_sqlx)?;
                    }
                    let finished = OffsetDateTime::now_utc();
                    let duration_ms = (finished - started).whole_milliseconds().max(0) as i64;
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
                return match apply {
                    Ok(()) => {
                        tx.commit().await.map_err(map_sqlx)?;
                        Ok(())
                    }
                    Err(err) => {
                        let _ = tx.rollback().await;
                        record_failed_attempt(
                            &pool,
                            &owner_kind,
                            &owner_id,
                            version,
                            started,
                            &err,
                        )
                        .await;
                        Err(err)
                    }
                };
            }
            let apply = async {
                for stmt in split_sql_statements(&up_sql) {
                    sqlx::query(sqlx::AssertSqlSafe(stmt.to_owned()))
                        .execute(&pool)
                        .await
                        .map_err(map_sqlx)?;
                }
                let finished = OffsetDateTime::now_utc();
                let duration_ms = (finished - started).whole_milliseconds().max(0) as i64;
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
                .execute(&pool)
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
                .execute(&pool)
                .await
                .map_err(map_sqlx)?;
                Ok::<(), DataError>(())
            }
            .await;
            match apply {
                Ok(()) => Ok(()),
                Err(err) => {
                    record_failed_attempt(&pool, &owner_kind, &owner_id, version, started, &err)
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
            if self.owner.kind != forge_data::MigrationOwnerKind::Host {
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
            if self.owner.kind != forge_data::MigrationOwnerKind::Host {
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

    #[test]
    fn ignores_semicolons_inside_comments() {
        let sql = r#"
CREATE INDEX a ON t (x);
-- One index per tenant; a row may appear in many tenants.
CREATE UNIQUE INDEX b ON t (y)
    WHERE (y IS NOT NULL);
/* Block; comment; with semicolons. */
CREATE INDEX c ON t (z);
"#;
        let parts = split_sql_statements(sql);
        assert_eq!(parts.len(), 3, "{parts:?}");
        assert_eq!(parts[0], "CREATE INDEX a ON t (x)");
        assert!(parts[1].contains("CREATE UNIQUE INDEX b"), "{parts:?}");
        assert!(parts[2].ends_with("CREATE INDEX c ON t (z)"), "{parts:?}");
    }
}
