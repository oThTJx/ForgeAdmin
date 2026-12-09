use forge_admin_runtime::MigrationContribution;
use forge_module_assistant::{migration_fragments, MODULE_ID};

#[test]
fn migration_fragments_contain_remap_conversation_and_fts() {
    let contrib = MigrationContribution::from_fragments(MODULE_ID, migration_fragments());
    assert!(contrib.owners.iter().any(|o| o == MODULE_ID));
    let names: Vec<_> = contrib.fragments.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "assistant-menu-owner-remap",
            "assistant-conversation",
            "assistant-postgres-fts"
        ]
    );
    assert!(contrib.fragments.iter().all(|f| f.module_id == MODULE_ID));
    assert_eq!(contrib.fragments[0].local_version, 1);
    assert_eq!(contrib.fragments[1].local_version, 2);
    assert_eq!(contrib.fragments[2].local_version, 3);
}

#[test]
fn conversation_and_kb_sql_are_idempotent() {
    let fragments = migration_fragments();
    let conversation = &fragments[1].up_sql;
    let fts = &fragments[2].up_sql;
    assert!(
        conversation.contains("IF NOT EXISTS"),
        "conversation SQL should be idempotent"
    );
    assert!(
        fts.contains("IF NOT EXISTS"),
        "kb FTS SQL should be idempotent"
    );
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
