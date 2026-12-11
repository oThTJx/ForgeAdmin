use forge_admin_runtime::MigrationContribution;
use forge_module_assistant::{migration_fragments, MODULE_ID};

#[test]
fn migration_fragments_contain_remap_fts_agent_and_drop() {
    let contrib = MigrationContribution::from_fragments(MODULE_ID, migration_fragments());
    assert!(contrib.owners.iter().any(|o| o == MODULE_ID));
    let names: Vec<_> = contrib.fragments.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "assistant-menu-owner-remap",
            "assistant-conversation-placeholder",
            "assistant-postgres-fts",
            "assistant-agent-store",
            "assistant-drop-legacy-conversation",
            "assistant-retention-tombstone",
            "assistant-run-seq",
            "assistant-kb-tenant",
            "assistant-turn-dedupe",
            "assistant-thread-list",
            "assistant-feedback",
        ]
    );
    assert!(contrib.fragments.iter().all(|f| f.module_id == MODULE_ID));
    assert_eq!(contrib.fragments[0].local_version, 1);
    assert_eq!(contrib.fragments[4].local_version, 5);
    assert_eq!(contrib.fragments[5].local_version, 6);
    assert_eq!(contrib.fragments[6].local_version, 7);
    assert_eq!(contrib.fragments[7].local_version, 8);
    assert_eq!(contrib.fragments[8].local_version, 9);
    assert_eq!(contrib.fragments[9].local_version, 10);
    assert_eq!(contrib.fragments[10].local_version, 11);
}

#[test]
fn agent_store_sql_covers_required_tables_and_scope_columns() {
    let sql = &migration_fragments()[3].up_sql;
    for needle in [
        "assistant_thread",
        "assistant_message",
        "assistant_run_event",
        "assistant_effect_outbox",
        "assistant_run_control",
        "assistant_run_lease",
        "assistant_model_attempt",
        "scope_key",
        "actor_user_id",
        "tenant_id",
        "single-tenant",
        "IF NOT EXISTS",
    ] {
        assert!(sql.contains(needle), "missing {needle}");
    }
}

#[test]
fn drop_legacy_conversation_is_present() {
    let drop = &migration_fragments()[4].up_sql;
    assert!(drop.contains("DROP TABLE IF EXISTS assistant_conversation"));
}

#[test]
fn kb_sql_is_idempotent() {
    let fts = &migration_fragments()[2].up_sql;
    assert!(
        fts.contains("IF NOT EXISTS"),
        "kb FTS SQL should be idempotent"
    );
}

#[test]
fn retention_tombstone_is_additive_and_content_free() {
    let sql = &migration_fragments()[5].up_sql;
    assert!(sql.contains("CREATE TABLE IF NOT EXISTS assistant_run_tombstone"));
    assert!(sql.contains("run_id"));
    assert!(sql.contains("scope_key"));
    assert!(sql.contains("actor_user_id"));
    assert!(!sql.contains("payload"));
    assert!(!sql.contains("message"));
}

#[test]
fn turn_dedupe_is_additive() {
    let sql = &migration_fragments()[8].up_sql;
    assert!(sql.contains("CREATE TABLE IF NOT EXISTS assistant_turn_dedupe"));
    assert!(sql.contains("client_turn_id"));
    assert!(sql.contains("PRIMARY KEY"));
}

#[test]
fn thread_list_adds_deleted_at_unix() {
    let sql = &migration_fragments()[9].up_sql;
    assert!(sql.contains("deleted_at_unix"));
    assert!(sql.contains("assistant_thread_list_idx"));
    assert!(sql.contains("ADD COLUMN IF NOT EXISTS"));
}

#[test]
fn feedback_table_is_unique_per_run_actor() {
    let sql = &migration_fragments()[10].up_sql;
    assert!(sql.contains("CREATE TABLE IF NOT EXISTS assistant_feedback"));
    assert!(sql.contains("PRIMARY KEY (run_id, actor_user_id)"));
    assert!(sql.contains("rating SMALLINT"));
}

#[test]
fn owner_remap_sql_only_updates_owner_id() {
    let remap = &migration_fragments()[0].up_sql;
    assert!(remap.contains("forge.host.assistant"));
    assert!(remap.contains("forge.host.kb"));
    assert!(remap.contains("forge.module.assistant"));
    assert!(remap.contains("ops.assistant"));
    assert!(remap.contains("ops.kb"));
    assert!(!remap.to_lowercase().contains("insert into forge_menus"));
    assert!(!remap.contains("menu_ids"));
}
