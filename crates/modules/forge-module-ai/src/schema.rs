//! AI control-plane schema baseline.

use forge_admin_runtime::MigrationFragment;

pub const SCHEMA_SQL: &str = include_str!("schema_baseline.sql");
pub const SCHEMA_V2_SQL: &str = include_str!("schema_v2.sql");
pub const SCHEMA_V3_SQL: &str = include_str!("schema_v3.sql");

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "schema-baseline", SCHEMA_SQL),
        MigrationFragment::new(2, "usage-ledger-columns", SCHEMA_V2_SQL),
        MigrationFragment::new(3, "invocation-usage-indexes", SCHEMA_V3_SQL),
    ]
}
