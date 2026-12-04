//! `forge migrate plan|check` — reuse forge-data Migrator checksum rules.

use crate::error::{CliError, CliResult};
use forge_data::{DataError, MemoryMigrationStore, Migration, MigrationStore, Migrator};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationPlan {
    pub pending: Vec<(i64, String)>,
    pub applied: Vec<(i64, String)>,
}

pub async fn plan(migrator: &Migrator, store: &dyn MigrationStore) -> CliResult<MigrationPlan> {
    store
        .ensure_table()
        .await
        .map_err(|e| CliError::Operational(e.to_string()))?;
    let applied_versions: HashSet<i64> = store
        .applied_versions()
        .await
        .map_err(|e| CliError::Operational(e.to_string()))?
        .into_iter()
        .collect();
    let mut pending = Vec::new();
    let mut applied = Vec::new();
    for m in migrator.migrations() {
        if applied_versions.contains(&m.version) {
            applied.push((m.version, m.name.clone()));
        } else {
            pending.push((m.version, m.name.clone()));
        }
    }
    Ok(MigrationPlan { pending, applied })
}

pub async fn check(migrator: &Migrator, store: &dyn MigrationStore) -> CliResult<()> {
    match migrator.check(store).await {
        Ok(()) => Ok(()),
        Err(DataError::ChecksumMismatch { version }) => Err(CliError::IncompatibleState(format!(
            "applied migration v{version} checksum changed"
        ))),
        Err(DataError::MissingChecksum { version }) => Err(CliError::IncompatibleState(format!(
            "applied migration v{version} is missing a checksum"
        ))),
        Err(e) => Err(CliError::Operational(e.to_string())),
    }
}

/// Demo migrations used when no host plan file is supplied.
pub fn sample_migrations() -> CliResult<Migrator> {
    Migrator::new(vec![
        Migration::new(1, "init", "CREATE TABLE t(id int)"),
        Migration::new(2, "add_name", "ALTER TABLE t ADD COLUMN name text"),
    ])
    .map_err(|e| CliError::Operational(e.to_string()))
}

pub async fn run_plan() -> CliResult<()> {
    let store = MemoryMigrationStore::new();
    let migrator = sample_migrations()?;
    let plan = plan(&migrator, &store).await?;
    println!("applied: {}", plan.applied.len());
    for (v, name) in &plan.applied {
        println!("  = {v} {name}");
    }
    println!("pending: {}", plan.pending.len());
    for (v, name) in &plan.pending {
        println!("  + {v} {name}");
    }
    Ok(())
}

pub async fn run_check() -> CliResult<()> {
    let store = MemoryMigrationStore::new();
    let migrator = sample_migrations()?;
    // Seed applied rows so check is meaningful against a clean sample store.
    // Demo only — not host/product ledger evidence (see forge-data tests).
    migrator
        .up(&store)
        .await
        .map_err(|e| CliError::Operational(e.to_string()))?;
    check(&migrator, &store).await?;
    println!("migrate check: ok (sample migrations)");
    Ok(())
}

/// Test helper: apply original SQL then check a changed migrator.
pub async fn check_changed_applied_sql() -> CliResult<()> {
    let store = MemoryMigrationStore::new();
    let original = Migrator::new(vec![Migration::new(1, "init", "CREATE TABLE t(id int)")])
        .map_err(|e| CliError::Operational(e.to_string()))?;
    original
        .up(&store)
        .await
        .map_err(|e| CliError::Operational(e.to_string()))?;
    let changed = Migrator::new(vec![Migration::new(1, "init", "CREATE TABLE t(id text)")])
        .map_err(|e| CliError::Operational(e.to_string()))?;
    check(&changed, &store).await
}
