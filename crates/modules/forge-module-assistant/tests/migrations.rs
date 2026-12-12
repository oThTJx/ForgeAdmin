use forge_admin_runtime::MigrationContribution;
use forge_module_assistant::{migration_fragments, MODULE_ID};

#[test]
fn assistant_schema_is_a_single_complete_baseline() {
    let contribution = MigrationContribution::from_fragments(MODULE_ID, migration_fragments());
    assert_eq!(contribution.owners, vec![MODULE_ID]);
    assert_eq!(contribution.fragments.len(), 1);
    let fragment = &contribution.fragments[0];
    assert_eq!(fragment.module_id, MODULE_ID);
    assert_eq!(fragment.local_version, 1);
    assert_eq!(fragment.name, "schema-baseline");

    for needle in [
        "forge_agent_runs",
        "forge_kb_docs",
        "assistant_thread",
        "assistant_message",
        "assistant_run_event",
        "assistant_effect_outbox",
        "assistant_run_control",
        "assistant_run_lease",
        "assistant_model_attempt",
        "assistant_run_tombstone",
        "assistant_turn_dedupe",
        "assistant_feedback",
        "scope_key",
        "actor_user_id",
        "tenant_id",
    ] {
        assert!(fragment.up_sql.contains(needle), "missing {needle}");
    }
    assert!(!fragment.up_sql.contains("forge.host.assistant"));
    assert!(!fragment.up_sql.contains("assistant_conversation"));
}
