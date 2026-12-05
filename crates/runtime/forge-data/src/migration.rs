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

/// Owner classification for the canonical schema ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MigrationOwnerKind {
    Host,
    Module,
    Extension,
}

impl MigrationOwnerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Module => "module",
            Self::Extension => "extension",
        }
    }

    pub fn parse(raw: &str) -> DataResult<Self> {
        match raw {
            "host" => Ok(Self::Host),
            "module" => Ok(Self::Module),
            "extension" => Ok(Self::Extension),
            other => Err(DataError::Message(format!(
                "unknown migration owner kind: {other}"
            ))),
        }
    }
}

/// Stable migration owner identity (`forge.host.*` / `forge.module.*`).
///
/// `MigrationOwnerKind::Extension` remains only so historical ledger rows can still
/// deserialize; new writes must use Module/Host.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MigrationOwner {
    pub kind: MigrationOwnerKind,
    pub id: String,
}

/// Canonical host ledger module id for namespaced migrations (Plan 2 Task 8).
pub const HOST_LEDGER_MODULE_ID: &str = "forge.host";

impl MigrationOwner {
    pub fn new(kind: MigrationOwnerKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
        }
    }

    /// Host ledger owner (`module_id = forge.host`). Prefer [`Self::host_ledger`].
    pub fn host_admin() -> Self {
        Self::host_ledger()
    }

    /// Host ledger owner used by [`NamespacedMigrator`] (`module_id = forge.host`).
    pub fn host_ledger() -> Self {
        Self::new(MigrationOwnerKind::Host, HOST_LEDGER_MODULE_ID)
    }

    pub fn module(id: impl Into<String>) -> Self {
        Self::new(MigrationOwnerKind::Module, id)
    }

    /// Construct an Extension-kind owner for **historical ledger fixtures only**.
    /// New registrations must use [`Self::module`].
    pub fn extension(id: impl Into<String>) -> Self {
        Self::new(MigrationOwnerKind::Extension, id)
    }

    /// Map historical `forge.plugin.*` / `forge.extension.*` ledger ids onto Module owners.
    pub fn from_legacy_plugin_id(plugin_id: &str) -> DataResult<Self> {
        match plugin_id {
            "forge.plugin.system" | "system" => Ok(Self::module("forge.module.system")),
            "forge.plugin.task" | "task" => Ok(Self::module("forge.module.task")),
            "forge.plugin.storage" | "storage" => Ok(Self::module("forge.module.storage")),
            "forge.plugin.orders" | "orders" | "forge.extension.orders" => {
                Ok(Self::module("forge.module.orders"))
            }
            "forge.plugin.crm" | "crm" | "forge.extension.crm" => {
                Ok(Self::module("forge.module.crm"))
            }
            other if other.starts_with("forge.module.") => Ok(Self::module(other)),
            other if other.starts_with("forge.extension.") => {
                // Historical extension ids collapse onto module ids.
                Ok(Self::module(other.replacen(
                    "forge.extension.",
                    "forge.module.",
                    1,
                )))
            }
            other if other.starts_with("forge.host.") => {
                Ok(Self::new(MigrationOwnerKind::Host, other))
            }
            other => Err(DataError::Message(format!(
                "ambiguous legacy migration owner id: {other}"
            ))),
        }
    }
}

/// Unique applied-migration identity across owners.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MigrationIdentity {
    pub owner: MigrationOwner,
    pub version: i64,
}

impl MigrationIdentity {
    pub fn new(owner: MigrationOwner, version: i64) -> Self {
        Self { owner, version }
    }
}

/// Outcome of a migration attempt (append-only history).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationAttemptOutcome {
    Success,
    Failure,
}

/// One append-only migration attempt row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationAttempt {
    pub identity: MigrationIdentity,
    pub host_version: Option<String>,
    pub started_at_unix: u64,
    pub finished_at_unix: Option<u64>,
    pub outcome: MigrationAttemptOutcome,
    pub error_summary: Option<String>,
}

/// One row from the applied-migration registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedMigration {
    pub version: i64,
    /// Present for canonical owned ledgers; absent only for pure in-memory fixtures.
    pub owner: Option<MigrationOwner>,
    pub name: String,
    /// `None` means a legacy row that has not been backfilled yet.
    pub checksum: Option<MigrationChecksum>,
    pub applied_at_unix: u64,
    pub host_version: Option<String>,
    pub duration_ms: Option<u64>,
}

impl AppliedMigration {
    pub fn identity(&self) -> Option<MigrationIdentity> {
        self.owner
            .clone()
            .map(|owner| MigrationIdentity::new(owner, self.version))
    }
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
            owner: None,
            name: name.into(),
            checksum: None,
            applied_at_unix: now_unix(),
            host_version: None,
            duration_ms: None,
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
                owner: None,
                name: name.to_string(),
                checksum: Some(checksum),
                applied_at_unix: now_unix(),
                host_version: None,
                duration_ms: None,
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
            self.executed.lock().expect("poison").push(sql.to_string());
            Ok(())
        })
    }
}

fn owner_key(owner: &MigrationOwner) -> String {
    format!("{}:{}", owner.kind.as_str(), owner.id)
}

/// In-memory multi-owner migration ledger (canonical ownership model).
#[derive(Default)]
pub struct MemoryOwnedMigrationLedger {
    by_owner: Mutex<HashMap<String, MemoryMigrationStore>>,
    attempts: Mutex<Vec<MigrationAttempt>>,
}

impl MemoryOwnedMigrationLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn for_owner(&self, owner: MigrationOwner) -> MemoryOwnedMigrationStoreHandle<'_> {
        let key = owner_key(&owner);
        let mut guard = self.by_owner.lock().expect("poison");
        guard.entry(key).or_default();
        drop(guard);
        MemoryOwnedMigrationStoreHandle {
            ledger: self,
            owner,
        }
    }

    pub fn attempts(&self) -> Vec<MigrationAttempt> {
        self.attempts.lock().expect("poison").clone()
    }

    pub fn record_attempt(&self, attempt: MigrationAttempt) {
        self.attempts.lock().expect("poison").push(attempt);
    }
}

/// Borrowed view of one owner's store inside [`MemoryOwnedMigrationLedger`].
pub struct MemoryOwnedMigrationStoreHandle<'a> {
    ledger: &'a MemoryOwnedMigrationLedger,
    owner: MigrationOwner,
}

impl MemoryOwnedMigrationStoreHandle<'_> {
    fn key(&self) -> String {
        owner_key(&self.owner)
    }

    fn with_store<R>(&self, f: impl FnOnce(&MemoryMigrationStore) -> R) -> R {
        let guard = self.ledger.by_owner.lock().expect("poison");
        f(guard.get(&self.key()).expect("owner store"))
    }
}

impl MigrationStore for MemoryOwnedMigrationStoreHandle<'_> {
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
            let owner = self.owner.clone();
            Ok(self.with_store(|store| {
                store
                    .applied
                    .lock()
                    .expect("poison")
                    .iter()
                    .cloned()
                    .map(|mut row| {
                        row.owner = Some(owner.clone());
                        row
                    })
                    .collect()
            }))
        })
    }

    fn record_applied<'a>(
        &'a self,
        version: i64,
        name: &'a str,
        checksum: MigrationChecksum,
    ) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let owner = self.owner.clone();
            let started = now_unix();
            self.with_store(|store| {
                store
                    .applied
                    .lock()
                    .expect("poison")
                    .push(AppliedMigration {
                        version,
                        owner: Some(owner.clone()),
                        name: name.to_string(),
                        checksum: Some(checksum),
                        applied_at_unix: started,
                        host_version: None,
                        duration_ms: Some(0),
                    });
            });
            self.ledger.record_attempt(MigrationAttempt {
                identity: MigrationIdentity::new(owner, version),
                host_version: None,
                started_at_unix: started,
                finished_at_unix: Some(started),
                outcome: MigrationAttemptOutcome::Success,
                error_summary: None,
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
            let mut map = self.ledger.by_owner.lock().expect("poison");
            let store = map.get_mut(&self.key()).expect("owner store");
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

impl MemoryOwnedMigrationLedger {
    /// Distinct module owner ids present in the ledger (excludes host).
    pub fn applied_module_ids(&self) -> Vec<String> {
        let guard = self.by_owner.lock().expect("poison");
        let mut ids: Vec<String> = guard
            .keys()
            .filter_map(|key| {
                let (kind, id) = key.split_once(':')?;
                (kind == MigrationOwnerKind::Module.as_str()).then(|| id.to_string())
            })
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }
}

/// One Module's migrations under a local version namespace.
#[derive(Debug, Clone)]
pub struct NamespacedMigrationSet {
    pub module_id: String,
    pub migrations: Vec<Migration>,
}

/// Host-first, then Module topological namespaces. Overlapping local versions are allowed.
pub struct NamespacedMigrator {
    host: Migrator,
    modules: Vec<(String, Migrator)>,
}

impl NamespacedMigrator {
    pub fn new(
        host_migrations: Vec<Migration>,
        module_sets: Vec<NamespacedMigrationSet>,
    ) -> DataResult<Self> {
        let host = Migrator::new(host_migrations)?;
        let mut modules = Vec::with_capacity(module_sets.len());
        let mut seen = HashSet::new();
        for set in module_sets {
            if set.module_id.trim().is_empty() {
                return Err(DataError::Message(
                    "namespaced migration module_id must not be empty".into(),
                ));
            }
            if set.module_id == HOST_LEDGER_MODULE_ID {
                return Err(DataError::Message(format!(
                    "module_id `{HOST_LEDGER_MODULE_ID}` is reserved for the host ledger"
                )));
            }
            if !seen.insert(set.module_id.clone()) {
                return Err(DataError::Message(format!(
                    "duplicate namespaced migration module_id: {}",
                    set.module_id
                )));
            }
            modules.push((set.module_id, Migrator::new(set.migrations)?));
        }
        Ok(Self { host, modules })
    }

    /// Apply pending host then module migrations. Returns newly applied `(module_id, local_version)`.
    pub async fn up_owned(
        &self,
        ledger: &MemoryOwnedMigrationLedger,
    ) -> DataResult<Vec<(String, i64)>> {
        let mut newly = Vec::new();
        {
            let store = ledger.for_owner(MigrationOwner::host_ledger());
            for version in self.host.up(&store).await? {
                newly.push((HOST_LEDGER_MODULE_ID.to_string(), version));
            }
        }
        for (module_id, migrator) in &self.modules {
            let store = ledger.for_owner(MigrationOwner::module(module_id.clone()));
            for version in migrator.up(&store).await? {
                newly.push((module_id.clone(), version));
            }
        }
        Ok(newly)
    }
}

/// Fail closed when the ledger contains Module migrations absent from the profile.
///
/// Host ledger id (`forge.host`) is ignored. Message format is stable for tests:
/// `module <id> has applied migrations; add a removal migration`.
pub fn guard_module_removal(
    ledger_module_ids: &[impl AsRef<str>],
    profile_module_ids: &[impl AsRef<str>],
) -> DataResult<()> {
    let profile: HashSet<&str> = profile_module_ids
        .iter()
        .map(|id| id.as_ref())
        .filter(|id| *id != HOST_LEDGER_MODULE_ID)
        .collect();
    let mut orphans: Vec<&str> = ledger_module_ids
        .iter()
        .map(|id| id.as_ref())
        .filter(|id| *id != HOST_LEDGER_MODULE_ID && !profile.contains(id))
        .collect();
    orphans.sort();
    orphans.dedup();
    if let Some(id) = orphans.first() {
        return Err(DataError::Message(format!(
            "module {id} has applied migrations; add a removal migration"
        )));
    }
    Ok(())
}
