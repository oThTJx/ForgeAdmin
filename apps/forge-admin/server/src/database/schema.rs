//! Host schema plan: baseline versions and the compiled Module fragment registry.
//!
//! Fresh databases start at local version 1 for every owner. Later changes
//! append `NNNN_*.sql` fragments; there is no historical replay path.

use std::collections::BTreeMap;

use forge_admin_runtime::MigrationFragment;
use forge_data::{Migration, NamespacedMigrationSet, HOST_LEDGER_MODULE_ID};

const HOST_SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

/// Post-schema owner id for row-level-security policies (runs after modules).
pub(crate) const RLS_OWNER_ID: &str = "forge.host.rls";

pub(crate) fn rls_migrations() -> Vec<Migration> {
    vec![
        Migration::new(
            1,
            "rls-policies",
            include_str!("rls/migrations/0001_policies.sql").to_string(),
        ),
        Migration::new(
            2,
            "tenant-products-policies",
            include_str!("rls/migrations/0002_tenant_products_policies.sql").to_string(),
        ),
    ]
}

pub(crate) fn host_migrations() -> Vec<Migration> {
    vec![
        Migration::new(1, "schema-baseline", HOST_SCHEMA_BASELINE.to_string()),
        Migration::new(
            2,
            "user-super-admin",
            include_str!("migrations/0002_user_super_admin.sql").to_string(),
        ),
        Migration::new(
            3,
            "session-product",
            include_str!("migrations/0003_session_product.sql").to_string(),
        ),
    ]
}

/// Host v1 baseline SQL (the fresh-install shortcut).
pub fn host_baseline_sql() -> &'static str {
    HOST_SCHEMA_BASELINE
}

/// Versions compiled into the host ledger.
pub fn host_versions() -> Vec<i64> {
    host_migrations()
        .iter()
        .map(|migration| migration.version)
        .collect()
}

/// Host max version for the "previous release" fixture (N-1 when possible).
pub fn previous_host_version() -> Option<i64> {
    let versions = host_versions();
    match versions.len() {
        0 => None,
        1 => versions.first().copied(),
        _ => versions.get(versions.len() - 2).copied(),
    }
}

/// Module fragments compiled into this binary (generated from `modules.toml`).
pub fn all_module_fragments() -> Vec<MigrationFragment> {
    let mut out = Vec::new();
    super::migration_registry::push_module_fragments(&mut out);
    out
}

/// Fragments for the Modules enabled by the resolved profile.
pub fn enabled_module_fragments(
    resolved: &forge_compose::ResolvedProfile,
) -> Vec<MigrationFragment> {
    let enabled = crate::catalog::enabled_module_ids(resolved);
    all_module_fragments()
        .into_iter()
        .filter(|fragment| enabled.contains(&fragment.module_id))
        .collect()
}

/// Group fragments by owner while preserving the incoming topological order.
pub(crate) fn group_module_sets(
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

/// Version-1 fragments only: what a fresh install applies as baselines.
pub fn baseline_only_fragments() -> Vec<MigrationFragment> {
    all_module_fragments()
        .into_iter()
        .filter(|fragment| fragment.local_version == 1)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{group_module_sets, host_migrations, HOST_SCHEMA_BASELINE};
    use forge_admin_runtime::{MigrationContribution, MigrationFragment};

    #[test]
    fn host_schema_is_one_clean_baseline_plus_versions() {
        let migrations = host_migrations();
        assert_eq!(migrations.len(), 3);
        assert_eq!(migrations[0].version, 1);
        assert_eq!(migrations[0].name, "schema-baseline");
        assert_eq!(migrations[1].version, 2);
        assert_eq!(migrations[1].name, "user-super-admin");
        assert_eq!(migrations[2].version, 3);
        assert_eq!(migrations[2].name, "session-product");
        assert!(HOST_SCHEMA_BASELINE.contains("CREATE TABLE public.forge_users"));
    }

    #[test]
    fn baseline_keeps_the_frozen_platform_admin_column_name() {
        // The rename lives in 0002; 0001 stays byte-for-byte historical.
        assert!(HOST_SCHEMA_BASELINE.contains("is_platform_admin boolean"));
        assert!(!HOST_SCHEMA_BASELINE.contains("is_super_admin"));
        let migrations = super::host_migrations();
        assert!(migrations[1]
            .up_sql
            .contains("RENAME COLUMN is_platform_admin TO is_super_admin"));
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
    fn registry_consistency_detects_drift() {
        let mut in_registry = MigrationFragment::new(1, "baseline", "SELECT 1");
        in_registry.module_id = "forge.module.a".into();
        let assembled_ok = vec![in_registry.clone()];
        assert!(super::assert_registry_matches(&assembled_ok, &assembled_ok).is_ok());
        let mut drifted = assembled_ok.clone();
        let mut extra = MigrationFragment::new(1, "baseline", "SELECT 2");
        extra.module_id = "forge.module.b".into();
        drifted.push(extra);
        let err = super::assert_registry_matches(&assembled_ok, &drifted).unwrap_err();
        assert!(err.contains("forge.module.b@1"), "{err}");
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

/// Fail when the hand-written registry and the assembled Module contributions
/// disagree (the CLI and boot must migrate the same set).
pub fn assert_registry_matches(
    enabled: &[MigrationFragment],
    assembled: &[MigrationFragment],
) -> Result<(), String> {
    fn key(fragment: &MigrationFragment) -> (String, i64, String, String) {
        (
            fragment.module_id.clone(),
            fragment.local_version,
            fragment.name.clone(),
            fragment.up_sql.clone(),
        )
    }
    let mut expected: Vec<_> = enabled.iter().map(key).collect();
    let mut actual: Vec<_> = assembled.iter().map(key).collect();
    expected.sort();
    actual.sort();
    if expected == actual {
        return Ok(());
    }
    let only_expected: Vec<String> = expected
        .iter()
        .filter(|row| !actual.contains(row))
        .map(|(m, v, _, _)| format!("{m}@{v}"))
        .collect();
    let only_assembled: Vec<String> = actual
        .iter()
        .filter(|row| !expected.contains(row))
        .map(|(m, v, _, _)| format!("{m}@{v}"))
        .collect();
    Err(format!(
        "migration registry drift: configured-only=[{}] assembled-only=[{}]",
        only_expected.join(", "),
        only_assembled.join(", ")
    ))
}
