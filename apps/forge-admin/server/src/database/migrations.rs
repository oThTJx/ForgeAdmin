//! Canonical product schema baseline plus Module migration contributions.
//!
//! Fresh databases start at local version 1 for every owner. There is no
//! historical replay path and no migration from pre-`forge_schema_migrations`
//! ledgers: an existing database must be recreated (or its schema reset) before
//! this baseline is applied.

use std::collections::BTreeMap;

use forge_admin_runtime::MigrationFragment;
use forge_data::{
    guard_module_removal, Migration, MigrationOwner, Migrator, NamespacedMigrationSet,
    NamespacedMigrator, HOST_LEDGER_MODULE_ID,
};
use forge_data_postgres::{list_applied_module_ids, PgDatabase, PgMigrationStore};

const HOST_SCHEMA_BASELINE: &str = include_str!("schema_baseline.sql");

fn host_migrations() -> Vec<Migration> {
    vec![Migration::new(
        1,
        "schema-baseline",
        HOST_SCHEMA_BASELINE.to_string(),
    )]
}

/// Module fragments compiled into this binary (used by tests / CLI without ModuleApp).
pub fn compiled_module_fragments() -> Vec<MigrationFragment> {
    let mut out = Vec::new();
    out.extend(
        forge_admin_runtime::MigrationContribution::from_fragments(
            forge_module_storage::MODULE_ID,
            forge_module_storage::migration_fragments(),
        )
        .fragments,
    );
    #[cfg(feature = "crm")]
    {
        out.extend(
            forge_admin_runtime::MigrationContribution::from_fragments(
                forge_module_crm::MODULE_ID,
                forge_module_crm::migration_fragments(),
            )
            .fragments,
        );
    }
    #[cfg(feature = "module-assistant")]
    {
        out.extend(
            forge_admin_runtime::MigrationContribution::from_fragments(
                forge_module_assistant::MODULE_ID,
                forge_module_assistant::migration_fragments(),
            )
            .fragments,
        );
    }
    out
}

/// Group fragments by owner while preserving the incoming topological order.
fn group_module_sets(
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
) -> Result<Vec<NamespacedMigrationSet>, String> {
    let mut order = Vec::new();
    let mut by_module: BTreeMap<String, Vec<Migration>> = BTreeMap::new();
    for fragment in module_fragments {
        let module_id = fragment.module_id.trim().to_string();
        if module_id.is_empty() {
            return Err("migration fragment missing module_id".into());
        }
        if module_id == HOST_LEDGER_MODULE_ID {
            return Err(format!(
                "module_id `{HOST_LEDGER_MODULE_ID}` is reserved for the host ledger"
            ));
        }
        if !by_module.contains_key(&module_id) {
            order.push(module_id.clone());
        }
        by_module
            .entry(module_id)
            .or_default()
            .push(fragment.into_migration());
    }
    Ok(order
        .into_iter()
        .map(|module_id| NamespacedMigrationSet {
            migrations: by_module.remove(&module_id).unwrap_or_default(),
            module_id,
        })
        .collect())
}

/// Apply the host baseline plus Module baselines in profile dependency order.
pub async fn run_with_fragments(
    db: &PgDatabase,
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
) -> Result<(), String> {
    let module_sets = group_module_sets(module_fragments)?;
    // Validate namespaces (duplicate local versions within a module, reserved ids).
    let _plan = NamespacedMigrator::new(host_migrations(), module_sets.clone())
        .map_err(|e| e.to_string())?;

    let host_store = PgMigrationStore::for_owner(db.clone(), MigrationOwner::host_ledger());
    let host_migrator = Migrator::new(host_migrations()).map_err(|e| e.to_string())?;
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
    Ok(())
}

/// Apply the host baseline and all compiled Module baselines.
pub async fn run(db: &PgDatabase) -> Result<(), String> {
    run_with_fragments(db, compiled_module_fragments()).await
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

#[cfg(test)]
mod tests {
    use super::{group_module_sets, host_migrations, HOST_SCHEMA_BASELINE};
    use forge_admin_runtime::{MigrationContribution, MigrationFragment};

    #[test]
    fn host_schema_is_one_clean_baseline() {
        let migrations = host_migrations();
        assert_eq!(migrations.len(), 1);
        assert_eq!(migrations[0].version, 1);
        assert_eq!(migrations[0].name, "schema-baseline");
        assert!(HOST_SCHEMA_BASELINE.contains("CREATE TABLE public.forge_users"));
    }

    #[test]
    fn baseline_contains_no_historical_replay_sql() {
        for marker in [
            "forge.plugin.",
            "forge.extension.",
            "assistant_conversation",
            "ADD COLUMN IF NOT EXISTS",
            "DROP TABLE",
            "UPDATE ",
        ] {
            assert!(
                !HOST_SCHEMA_BASELINE.contains(marker),
                "host baseline must not contain `{marker}`"
            );
        }
    }

    #[test]
    fn module_set_order_follows_fragment_order() {
        let distribution = MigrationContribution::from_fragments(
            "forge.module.distribution",
            vec![MigrationFragment::new(1, "baseline", "SELECT 1")],
        );
        let mall = MigrationContribution::from_fragments(
            "forge.module.mall",
            vec![MigrationFragment::new(1, "baseline", "SELECT 1")],
        );
        let sets = group_module_sets(distribution.fragments.into_iter().chain(mall.fragments))
            .expect("sets");
        assert_eq!(sets[0].module_id, "forge.module.distribution");
        assert_eq!(sets[1].module_id, "forge.module.mall");
    }
}
