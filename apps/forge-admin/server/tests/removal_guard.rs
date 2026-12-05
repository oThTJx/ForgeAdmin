//! Plan 2 Task 8: removing a migrated module fails closed at startup.

use forge_data::{guard_module_removal, HOST_LEDGER_MODULE_ID};

#[test]
fn removal_guard_rejects_orphaned_module_migrations() {
    let err = guard_module_removal(
        &[
            HOST_LEDGER_MODULE_ID,
            "forge.module.distribution",
            "forge.module.mall",
        ],
        &["forge.module.distribution"],
    )
    .expect_err("mall still in ledger");
    let msg = err.to_string();
    assert!(
        msg.contains("forge.module.mall") && msg.contains("removal migration"),
        "{msg}"
    );
}

#[test]
fn removal_guard_allows_host_only_and_matching_profile() {
    guard_module_removal(&[HOST_LEDGER_MODULE_ID], &[] as &[&str]).expect("host alone");
    guard_module_removal(
        &["forge.module.distribution", "forge.module.mall"],
        &["forge.module.distribution", "forge.module.mall"],
    )
    .expect("matched profile");
}
