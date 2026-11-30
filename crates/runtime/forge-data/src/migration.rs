//! Migration contract (ADR-006 / ADR-012). Driver-agnostic.

use crate::error::{DataError, DataResult};
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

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
}

/// Persistence for applied migration versions + raw SQL execution.
pub trait MigrationStore: Send + Sync {
    fn ensure_table<'a>(&'a self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>>;

    fn applied_versions<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<i64>>> + Send + 'a>>;

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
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
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.execute_sql(up_sql).await?;
            self.record_applied(version, name).await?;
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

    /// Apply pending migrations in version order. Idempotent.
    pub async fn up(&self, store: &dyn MigrationStore) -> DataResult<Vec<i64>> {
        store.ensure_table().await?;
        store.acquire_migrate_lock().await?;
        let result = async {
            let applied: HashSet<i64> = store.applied_versions().await?.into_iter().collect();
            let mut newly = Vec::new();
            for m in &self.migrations {
                if applied.contains(&m.version) {
                    continue;
                }
                store.apply_migration(m.version, &m.name, &m.up_sql).await?;
                newly.push(m.version);
            }
            Ok(newly)
        }
        .await;
        let _ = store.release_migrate_lock().await;
        result
    }
}

/// In-memory store for Migrator unit tests (not durable).
#[derive(Default)]
pub struct MemoryMigrationStore {
    applied: Mutex<Vec<(i64, String)>>,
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
        self.applied.lock().expect("poison").clone()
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
                .map(|(v, _)| *v)
                .collect())
        })
    }

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.applied
                .lock()
                .expect("poison")
                .push((version, name.to_string()));
            Ok(())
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
