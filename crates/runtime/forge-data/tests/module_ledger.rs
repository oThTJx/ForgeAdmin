use forge_data::{
    guard_module_removal, MemoryOwnedMigrationLedger, Migration, NamespacedMigrationSet,
    NamespacedMigrator, HOST_LEDGER_MODULE_ID,
};

#[tokio::test]
async fn overlapping_local_versions_apply_in_dependency_order() {
    let ledger = MemoryOwnedMigrationLedger::new();
    let migrator = NamespacedMigrator::new(
        vec![Migration::new(1, "host-init", "CREATE TABLE host(v int)")],
        vec![
            NamespacedMigrationSet {
                module_id: "forge.module.distribution".into(),
                migrations: vec![Migration::new(1, "dist-init", "CREATE TABLE dist(id text)")],
            },
            NamespacedMigrationSet {
                module_id: "forge.module.mall".into(),
                // Overlaps local version 1 with distribution — allowed across namespaces.
                migrations: vec![Migration::new(1, "mall-init", "CREATE TABLE mall(id text)")],
            },
        ],
    )
    .expect("plan");

    let applied = migrator.up_owned(&ledger).await.expect("up");
    assert_eq!(
        applied,
        vec![
            (HOST_LEDGER_MODULE_ID.to_string(), 1),
            ("forge.module.distribution".into(), 1),
            ("forge.module.mall".into(), 1),
        ]
    );

    // Rerun is a no-op.
    let again = migrator.up_owned(&ledger).await.expect("rerun");
    assert!(again.is_empty());
}

#[test]
fn removing_migrated_module_fails_guard() {
    let err = guard_module_removal(
        &[
            "forge.host",
            "forge.module.distribution",
            "forge.module.mall",
        ],
        &["forge.module.distribution"], // mall removed from profile
    )
    .expect_err("orphaned mall");
    let msg = err.to_string();
    assert!(
        msg.contains("forge.module.mall") && msg.contains("removal migration"),
        "{msg}"
    );
}

#[test]
fn host_ledger_id_is_ignored_by_removal_guard() {
    guard_module_removal(&[HOST_LEDGER_MODULE_ID], &[] as &[&str]).expect("host alone ok");
}
