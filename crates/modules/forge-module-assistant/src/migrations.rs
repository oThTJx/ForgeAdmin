//! Assistant Module migration fragments.

use forge_admin_runtime::MigrationFragment;

use forge_assistant::{ASSISTANT_AGENT_SCHEMA_SQL, ASSISTANT_RETENTION_SCHEMA_SQL};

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

/// Development-stage cutover: drop the old one-tool conversation table.
pub const DROP_LEGACY_CONVERSATION_SQL: &str = r#"
DROP TABLE IF EXISTS assistant_conversation;
"#;

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "assistant-menu-owner-remap", MENU_OWNER_REMAP_SQL),
        // Historical ledger slot (formerly create conversation). Do not renumber.
        MigrationFragment::new(2, "assistant-conversation-placeholder", "SELECT 1;"),
        MigrationFragment::new(
            3,
            "assistant-postgres-fts",
            forge_assistant::PG_KB_SCHEMA_SQL,
        ),
        MigrationFragment::new(4, "assistant-agent-store", ASSISTANT_AGENT_SCHEMA_SQL),
        MigrationFragment::new(
            5,
            "assistant-drop-legacy-conversation",
            DROP_LEGACY_CONVERSATION_SQL,
        ),
        MigrationFragment::new(
            6,
            "assistant-retention-tombstone",
            ASSISTANT_RETENTION_SCHEMA_SQL,
        ),
    ]
}
