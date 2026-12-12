use forge_admin_runtime::MigrationFragment;

pub const SCHEMA_BASELINE: &str = include_str!("schema_baseline.sql");

pub fn payment_migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        SCHEMA_BASELINE,
    )]
}
