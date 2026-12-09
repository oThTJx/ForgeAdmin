//! Assistant Module migration fragments.

use forge_admin_runtime::MigrationFragment;

use crate::store::SCHEMA_SQL;

/// Remap legacy Host-owned assistant/KB menu rows onto this Module.
pub const MENU_OWNER_REMAP_SQL: &str = r#"
UPDATE forge_menus
   SET owner_id = 'forge.module.assistant'
 WHERE id = 'ops.assistant'
   AND owner_id = 'forge.host.assistant';
UPDATE forge_menus
   SET owner_id = 'forge.module.assistant'
 WHERE id = 'ops.kb'
   AND owner_id = 'forge.host.kb';
"#;

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "assistant-menu-owner-remap", MENU_OWNER_REMAP_SQL),
        MigrationFragment::new(2, "assistant-conversation", SCHEMA_SQL),
        MigrationFragment::new(3, "assistant-postgres-fts", forge_assistant::PG_KB_SCHEMA_SQL),
    ]
}
