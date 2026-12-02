//! Migration contract (ADR-006 / ADR-012). Driver-agnostic.

use crate::error::{DataError, DataResult};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// SHA-256 digest of a migration's immutable identity (`name` + `up_sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MigrationChecksum(pub [u8; 32]);

impl MigrationChecksum {
    pub fn compute(name: &str, up_sql: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(name.as_bytes());
        hasher.update([0xff]);
        hasher.update(up_sql.as_bytes());
        Self(hasher.finalize().into())
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn from_bytes(bytes: &[u8]) -> DataResult<Self> {
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| DataError::Message("migration checksum must be 32 bytes".into()))?;
        Ok(Self(arr))
    }
}

#[derive(Debug, Clone)]
pub struct Migration {
    pub version: i64,
    pub name: String,
    pub up_sql: String,
    pub down_sql: Option<String>,
}

impl Migration {
    pub fn new(version: i64, name: impl Into<String>, up_sql: impl Into<String>) -> Self {
        Self {
            version,
            name: name.into(),
            up_sql: up_sql.into(),
            down_sql: None,
        }
    }

    pub fn down(mut self, sql: impl Into<String>) -> Self {
        self.down_sql = Some(sql.into());
        self
    }

    pub fn checksum(&self) -> MigrationChecksum {
        MigrationChecksum::compute(&self.name, &self.up_sql)
    }
}

/// One row from the applied-migration registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedMigration {
    pub version: i64,
    pub name: String,
    /// `None` means a legacy row that has not been backfilled yet.
    pub checksum: Option<MigrationChecksum>,
    pub applied_at_unix: u64,
}

/// Persistence for applied migration versions + raw SQL execution.
pub trait MigrationStore: Send + Sync {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>>;

    fn applied_versions<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<i64>>> + Send + 'a>>;

    /// Full registry including checksums (preferred over [`Self::applied_versions`]).
    fn applied_registry<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<AppliedMigration>>> + Send + 'a>>;

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>>;

    /// Fill a missing historical checksum exactly once. Refuses to overwrite.
    fn backfill_checksum<'a>(
        &'a self,
        version: i64,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>>;

    fn execute_sql<'a>(
        &'a self,
        sql: &'a str,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>>;

    /// Run `up_sql` then record version as one logical unit.
    /// Drivers that support transactions should make this atomic.
    fn apply_migration<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        up_sql: &'a str,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.execute_sql(up_sql).await?;
            self.record_applied(version, name, checksum).await?;
            Ok(())
        })
    }

    /// Exclusive migrate lock (multi-instance). Default no-op.
    fn acquire_migrate_lock<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn release_migrate_lock<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
pub struct Migrator {
    migrations: Vec<Migration>,
}

impl Migrator {
    pub fn new(mut migrations: Vec<Migration>) -> DataResult<Self> {
        migrations.sort_by_key(|m| m.version);
        let mut seen = HashSet::new();
        for m in &migrations {
            if m.version <= 0 {
                return Err(DataError::Message(format!(
                    "migration version must be > 0: {}",
                    m.version
                )));
            }
            if !seen.insert(m.version) {
                return Err(DataError::Message(format!(
                    "duplicate migration version: {}",
                    m.version
                )));
            }
        }
        Ok(Self { migrations })
    }

    pub fn migrations(&self) -> &[Migration] {
        &self.migrations
    }

    /// Verify applied checksums without executing SQL.
    pub async fn check(&self, store: &dyn MigrationStore) -> DataResult<()> {
        store.ensure_table().await?;
        let registry = store.applied_registry().await?;
        let by_version: HashMap<i64, &Migration> =
            self.migrations.iter().map(|m| (m.version, m)).collect();

        for applied in &registry {
            let Some(current) = by_version.get(&applied.version) else {
                // Applied versions absent from the current set are tolerated
                // (historical down/removed); checksum checks only cover present ones.
                continue;
            };
            let expected = current.checksum();
            match applied.checksum {
                None => {
                    return Err(DataError::MissingChecksum {
                        version: applied.version,
                    });
                }
                Some(stored) if stored != expected => {
                    return Err(DataError::ChecksumMismatch {
                        version: applied.version,
                    });
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// Apply pending migrations in version order. Idempotent.
    ///
    /// Runs [`Self::check`] first so changed applied SQL cannot proceed.
    pub async fn up(&self, store: &dyn MigrationStore) -> DataResult<Vec<i64>> {
        store.ensure_table().await?;
        store.acquire_migrate_lock().await?;
        let result = async {
            self.check(store).await?;
            let applied: HashSet<i64> = store.applied_versions().await?.into_iter().collect();
            let mut newly = Vec::new();
            for m in &self.migrations {
                if applied.contains(&m.version) {
                    continue;
                }
                store
                    .apply_migration(m.version, &m.name, &m.up_sql, m.checksum())
                    .await?;
                newly.push(m.version);
            }
            Ok(newly)
        }
        .await;
        let _ = store.release_migrate_lock().await;
        result
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// In-memory store for Migrator unit tests (not durable).
#[derive(Default)]
pub struct MemoryMigrationStore {
    applied: Mutex<Vec<AppliedMigration>>,
    executed: Mutex<Vec<String>>,
}

impl MemoryMigrationStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn executed_sql(&self) -> Vec<String> {
        self.executed.lock().expect("poison").clone()
    }

    pub fn applied(&self) -> Vec<(i64, String)> {
        self.applied
            .lock()
            .expect("poison")
            .iter()
            .map(|row| (row.version, row.name.clone()))
            .collect()
    }

    /// Test helper: insert a legacy row with no checksum.
    pub fn insert_legacy(&self, version: i64, name: impl Into<String>) {
        self.applied.lock().expect("poison").push(AppliedMigration {
            version,
            name: name.into(),
            checksum: None,
            applied_at_unix: now_unix(),
        });
    }
}

impl MigrationStore for MemoryMigrationStore {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn applied_versions<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<i64>>> + Send + 'a>> {
        Box::pin(async move {
            Ok(self
                .applied
                .lock()
                .expect("poison")
                .iter()
                .map(|row| row.version)
                .collect())
        })
    }

    fn applied_registry<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<AppliedMigration>>> + Send + 'a>> {
        Box::pin(async move { Ok(self.applied.lock().expect("poison").clone()) })
    }

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.applied.lock().expect("poison").push(AppliedMigration {
                version,
                name: name.to_string(),
                checksum: Some(checksum),
                applied_at_unix: now_unix(),
            });
            Ok(())
        })
    }

    fn backfill_checksum<'a>(
        &'a self,
        version: i64,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let mut guard = self.applied.lock().expect("poison");
            let row = guard
                .iter_mut()
                .find(|row| row.version == version)
                .ok_or(DataError::NotFound)?;
            match row.checksum {
                Some(existing) if existing != checksum => {
                    return Err(DataError::ChecksumMismatch { version });
                }
                Some(_) => Ok(()),
                None => {
                    row.checksum = Some(checksum);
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
            self.executed.lock().expect("poison").push(sql.to_string());
            Ok(())
        })
    }
}

/// Per-plugin migration ledger (independent of the host `forge_migrations` table).
#[derive(Default)]
pub struct MemoryPluginMigrationLedger {
    by_plugin: Mutex<HashMap<String, MemoryMigrationStore>>,
}

impl MemoryPluginMigrationLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn for_plugin(&self, plugin_id: &str) -> MemoryMigrationStoreHandle<'_> {
        let mut guard = self.by_plugin.lock().expect("poison");
        guard.entry(plugin_id.to_string()).or_default();
        drop(guard);
        MemoryMigrationStoreHandle {
            ledger: self,
            plugin_id: plugin_id.to_string(),
        }
    }
}

/// Borrowed view of one plugin's migration store inside [`MemoryPluginMigrationLedger`].
pub struct MemoryMigrationStoreHandle<'a> {
    ledger: &'a MemoryPluginMigrationLedger,
    plugin_id: String,
}

impl MemoryMigrationStoreHandle<'_> {
    fn with_store<R>(&self, f: impl FnOnce(&MemoryMigrationStore) -> R) -> R {
        let guard = self.ledger.by_plugin.lock().expect("poison");
        f(guard.get(&self.plugin_id).expect("plugin store"))
    }
}

impl MigrationStore for MemoryMigrationStoreHandle<'_> {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn applied_versions<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<i64>>> + Send + 'a>> {
        Box::pin(async move {
            Ok(self.with_store(|store| {
                store
                    .applied
                    .lock()
                    .expect("poison")
                    .iter()
                    .map(|row| row.version)
                    .collect()
            }))
        })
    }

    fn applied_registry<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<AppliedMigration>>> + Send + 'a>> {
        Box::pin(async move {
            Ok(self.with_store(|store| store.applied.lock().expect("poison").clone()))
        })
    }

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.with_store(|store| {
                store
                    .applied
                    .lock()
                    .expect("poison")
                    .push(AppliedMigration {
                        version,
                        name: name.to_string(),
                        checksum: Some(checksum),
                        applied_at_unix: now_unix(),
                    });
            });
            Ok(())
        })
    }

    fn backfill_checksum<'a>(
        &'a self,
        version: i64,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let mut map = self.ledger.by_plugin.lock().expect("poison");
            let store = map.get_mut(&self.plugin_id).expect("plugin store");
            let mut guard = store.applied.lock().expect("poison");
            let row = guard
                .iter_mut()
                .find(|row| row.version == version)
                .ok_or(DataError::NotFound)?;
            match row.checksum {
                Some(existing) if existing != checksum => {
                    Err(DataError::ChecksumMismatch { version })
                }
                Some(_) => Ok(()),
                None => {
                    row.checksum = Some(checksum);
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
            self.with_store(|store| {
                store.executed.lock().expect("poison").push(sql.to_string());
            });
            Ok(())
        })
    }
}
