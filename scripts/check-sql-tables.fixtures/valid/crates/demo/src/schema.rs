//! Fixture: a compiled migration whose SQL lives in a Rust constant, the shape
//! `forge.module.assistant` uses (`PG_KB_SCHEMA_SQL`). The gate must follow the
//! constant, otherwise a legitimately created table looks dangling.

use forge_admin_runtime::MigrationFragment;

pub const DEMO_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_demo_audit (
    id text PRIMARY KEY,
    tenant_id text NOT NULL
);
"#;

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        DEMO_SCHEMA_SQL,
    )]
}