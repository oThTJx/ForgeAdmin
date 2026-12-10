//! One-shot legacy RBAC -> v2 data migration as a ledger-backed seeder.
//!
//! The DDL (`forge_roles` v2 columns) ships as host migrations 23/24; only the
//! **data** move (legacy `permissions` list -> menu-node grants, scope /
//! `builtin` derivation, `DROP COLUMN permissions`) happens here, exactly once
//! per database because the seed ledger records this version.

use forge_module_system::{SharedCatalog, RBAC_MIGRATION_LOCK_TIMEOUT_MS};
use forge_seed::{report, SeedContext, SeedFuture, SeedReport, Seeder};

pub struct RbacV2Seeder {
    pub catalog: SharedCatalog,
}

impl Seeder for RbacV2Seeder {
    fn id(&self) -> &'static str {
        "forge.module.system.rbac_v2"
    }

    fn version(&self) -> u64 {
        1
    }

    /// Runs after the menu seeds (10) and before the admin role/user (20): the
    /// legacy grants map onto real menu nodes, and the seeded `builtin` role is
    /// then created against the migrated schema.
    fn order(&self) -> i32 {
        15
    }

    fn checksum(&self) -> &str {
        "v1-role-menu-nodes-datascope"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            // The migration opens its own transaction and applies
            // `SET LOCAL lock_timeout` (< 30s) there, so a session stuck on the
            // `forge_roles` DDL aborts instead of hanging boot.
            let out = self
                .catalog
                .migrate_rbac_v2_bounded(RBAC_MIGRATION_LOCK_TIMEOUT_MS)
                .await
                .map_err(|e| migration_error(self.id(), e))?;
            Ok(report(
                out.roles_migrated + u64::from(out.permissions_column_dropped),
                out.roles_preserved,
            ))
        })
    }
}

/// Turn a raw driver error into an actionable seed failure. A lock timeout
/// surfaces as `SQLSTATE 55P03` / "canceling statement due to lock timeout" —
/// the operator needs to know that retrying once the current admin writes finish
/// is enough, not that the upgrade is broken.
fn migration_error(id: &str, raw: String) -> forge_seed::SeedError {
    let lower = raw.to_lowercase();
    let timed_out = lower.contains("lock timeout") || lower.contains("55p03");
    let message = if timed_out {
        format!(
            "rbac v2 migration timed out waiting for forge_roles lock; retry after current \
             admin writes finish (driver: {raw})"
        )
    } else {
        format!("rbac v2 migration failed before rewriting role grants: {raw}")
    };
    forge_seed::SeedError::RunFailed {
        id: id.into(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::migration_error;

    #[test]
    fn lock_timeout_gets_an_actionable_message() {
        let err = migration_error(
            "forge.module.system.rbac_v2",
            "db: error returned from database: canceling statement due to lock timeout".to_string(),
        );
        let forge_seed::SeedError::RunFailed { message, .. } = err else {
            panic!("expected RunFailed");
        };
        assert!(
            message.contains("timed out waiting for forge_roles lock"),
            "{message}"
        );
        assert!(message.contains("retry after current admin writes finish"));
    }

    #[test]
    fn other_errors_are_prefixed_not_rewritten() {
        let err = migration_error(
            "forge.module.system.rbac_v2",
            "db: relation \"forge_roles\" does not exist".to_string(),
        );
        let forge_seed::SeedError::RunFailed { message, .. } = err else {
            panic!("expected RunFailed");
        };
        assert!(message.contains("rbac v2 migration failed"));
        assert!(message.contains("relation \"forge_roles\""));
    }
}
