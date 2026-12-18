//! AI control-plane schema baseline.

use forge_admin_runtime::MigrationFragment;

pub const SCHEMA_SQL: &str = include_str!("migrations/0001_baseline.sql");

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(1, "schema-baseline", SCHEMA_SQL)]
}
