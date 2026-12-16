//! Assistant Module schema baseline.

use forge_admin_runtime::MigrationFragment;
use forge_assistant::{ASSISTANT_AGENT_SCHEMA_SQL, PG_KB_SCHEMA_SQL};

/// Runtime assistant + knowledge-base tables owned by `forge.module.assistant`.
pub fn schema_baseline() -> String {
    format!("{ASSISTANT_AGENT_SCHEMA_SQL}\n{PG_KB_SCHEMA_SQL}")
}

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        schema_baseline(),
    )]
}
