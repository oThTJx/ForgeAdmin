//! Host schema runner: apply, verify and status per migration owner.

use forge_admin_runtime::MigrationFragment;
use forge_data::{
    guard_module_removal, MigrationOwner, MigrationOwnerKind, Migrator, NamespacedMigrator,
};
use forge_data_postgres::{list_applied_module_ids, PgDatabase, PgMigrationStore};

use super::schema::{group_module_sets, host_migrations, rls_migrations, RLS_OWNER_ID};
/// One owner's applied/pending snapshot for `migrate status`.
#[derive(Debug, Clone)]
pub struct OwnerMigrationStatus {
    pub owner_id: String,
    pub applied: usize,
    pub pending: Vec<i64>,
    pub drift: Vec<i64>,
}

pub async fn status(
    db: &PgDatabase,
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
) -> Result<Vec<OwnerMigrationStatus>, String> {
    let module_sets = group_module_sets(module_fragments)?;
    let mut rows = Vec::new();
    let host_store = PgMigrationStore::for_owner(db.clone(), MigrationOwner::host_ledger());
    let host_migrator = Migrator::new(host_migrations()).map_err(|e| e.to_string())?;
    let status = host_migrator
        .status(&host_store)
        .await
        .map_err(|e| e.to_string())?;
    rows.push(OwnerMigrationStatus {
        owner_id: forge_data::HOST_LEDGER_MODULE_ID.to_string(),
        applied: status.applied.len(),
        pending: status.pending,
        drift: status.drift,
    });
    for set in module_sets {
        let owner_id = set.module_id.clone();
        let store =
            PgMigrationStore::for_owner(db.clone(), MigrationOwner::module(owner_id.clone()));
        let migrator = Migrator::new(set.migrations).map_err(|e| e.to_string())?;
        let status = migrator.status(&store).await.map_err(|e| e.to_string())?;
        rows.push(OwnerMigrationStatus {
            owner_id,
            applied: status.applied.len(),
            pending: status.pending,
            drift: status.drift,
        });
    }
    let store = PgMigrationStore::for_owner(db.clone(), rls_owner());
    let migrator = Migrator::new(rls_migrations()).map_err(|e| e.to_string())?;
    let status = migrator.status(&store).await.map_err(|e| e.to_string())?;
    rows.push(OwnerMigrationStatus {
        owner_id: RLS_OWNER_ID.to_string(),
        applied: status.applied.len(),
        pending: status.pending,
        drift: status.drift,
    });
    Ok(rows)
}

/// Apply the host baseline plus Module baselines in profile dependency order.
pub async fn apply(
    db: &PgDatabase,
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
) -> Result<(), String> {
    apply_at_host(db, module_fragments, None).await
}

/// Apply host migrations up to `host_limit` (None = all) plus the given module
/// sets. Used by the N-1 upgrade gate to reconstruct the previous release.
pub async fn apply_at_host(
    db: &PgDatabase,
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
    host_limit: Option<i64>,
) -> Result<(), String> {
    // Several hosts or workers may boot against one database at the same time;
    // serialize DDL so concurrent `CREATE TABLE IF NOT EXISTS` cannot collide in
    // the catalog's type index.
    let lock = db.lock_schema_bootstrap().await?;
    let result = apply_at_host_locked(db, module_fragments, host_limit).await;
    db.unlock_schema_bootstrap(lock).await;
    result
}

async fn apply_at_host_locked(
    db: &PgDatabase,
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
    host_limit: Option<i64>,
) -> Result<(), String> {
    let module_sets = group_module_sets(module_fragments)?;
    let host_migrations = host_migrations()
        .into_iter()
        .filter(|migration| {
            host_limit
                .map(|limit| migration.version <= limit)
                .unwrap_or(true)
        })
        .collect::<Vec<_>>();
    // Validate namespaces (duplicate local versions within a module, reserved ids).
    let _plan = NamespacedMigrator::new(host_migrations.clone(), module_sets.clone())
        .map_err(|e| e.to_string())?;

    let host_store = PgMigrationStore::for_owner(db.clone(), MigrationOwner::host_ledger());
    let host_migrator = Migrator::new(host_migrations).map_err(|e| e.to_string())?;
    host_migrator
        .up(&host_store)
        .await
        .map_err(|e| e.to_string())?;

    for set in module_sets {
        let store =
            PgMigrationStore::for_owner(db.clone(), MigrationOwner::module(set.module_id.clone()));
        let migrator = Migrator::new(set.migrations).map_err(|e| e.to_string())?;
        migrator.up(&store).await.map_err(|e| e.to_string())?;
    }
    let store = PgMigrationStore::for_owner(db.clone(), rls_owner());
    let migrator = Migrator::new(rls_migrations()).map_err(|e| e.to_string())?;
    migrator.up(&store).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Verify the host baseline plus Module baselines without writing schema.
pub async fn verify(
    db: &PgDatabase,
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
) -> Result<(), String> {
    let module_sets = group_module_sets(module_fragments)?;
    let _plan = NamespacedMigrator::new(host_migrations(), module_sets.clone())
        .map_err(|e| e.to_string())?;

    let host_store = PgMigrationStore::for_owner(db.clone(), MigrationOwner::host_ledger());
    let host_migrator = Migrator::new(host_migrations()).map_err(|e| e.to_string())?;
    host_migrator
        .verify(&host_store)
        .await
        .map_err(|e| e.to_string())?;

    for set in module_sets {
        let store =
            PgMigrationStore::for_owner(db.clone(), MigrationOwner::module(set.module_id.clone()));
        let migrator = Migrator::new(set.migrations).map_err(|e| e.to_string())?;
        migrator.verify(&store).await.map_err(|e| e.to_string())?;
    }
    let store = PgMigrationStore::for_owner(db.clone(), rls_owner());
    let migrator = Migrator::new(rls_migrations()).map_err(|e| e.to_string())?;
    migrator.verify(&store).await.map_err(|e| e.to_string())?;
    Ok(())
}

fn rls_owner() -> MigrationOwner {
    MigrationOwner::new(MigrationOwnerKind::Host, RLS_OWNER_ID)
}

/// Fail closed when the ledger still has Module migrations for ids absent from the profile.
pub async fn assert_removal_guard(
    db: &PgDatabase,
    profile_module_ids: &[String],
) -> Result<(), String> {
    let ledger_ids = list_applied_module_ids(db)
        .await
        .map_err(|e| e.to_string())?;
    guard_module_removal(&ledger_ids, profile_module_ids).map_err(|e| e.to_string())
}
