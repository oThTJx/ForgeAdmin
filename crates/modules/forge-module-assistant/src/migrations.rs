//! Assistant Module migration fragments.

use forge_admin_runtime::MigrationFragment;

use forge_assistant::{
    ASSISTANT_AGENT_SCHEMA_SQL, ASSISTANT_FEEDBACK_SCHEMA_SQL, ASSISTANT_RETENTION_SCHEMA_SQL,
    ASSISTANT_THREAD_LIST_SCHEMA_SQL, ASSISTANT_TURN_DEDUPE_SCHEMA_SQL,
};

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

/// Per-run atomic event sequence counter (Phase 0 Task 4).
pub const ASSISTANT_RUN_SEQ_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS assistant_run_seq (
  run_id TEXT PRIMARY KEY,
  next_seq BIGINT NOT NULL
);
INSERT INTO assistant_run_seq (run_id, next_seq)
SELECT run_id, COALESCE(MAX(seq), 0) + 1
  FROM assistant_run_event GROUP BY run_id
ON CONFLICT (run_id) DO NOTHING;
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
        MigrationFragment::new(7, "assistant-run-seq", ASSISTANT_RUN_SEQ_SQL),
        MigrationFragment::new(
            8,
            "assistant-kb-tenant",
            forge_assistant::PG_KB_TENANT_MIGRATION_SQL,
        ),
        MigrationFragment::new(
            9,
            "assistant-turn-dedupe",
            ASSISTANT_TURN_DEDUPE_SCHEMA_SQL,
        ),
        MigrationFragment::new(
            10,
            "assistant-thread-list",
            ASSISTANT_THREAD_LIST_SCHEMA_SQL,
        ),
        MigrationFragment::new(
            11,
            "assistant-feedback",
            ASSISTANT_FEEDBACK_SCHEMA_SQL,
        ),
    ]
}
