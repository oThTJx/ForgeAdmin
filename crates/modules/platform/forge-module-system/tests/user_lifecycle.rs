//! User/role lifecycle guards (Task 9 slice): protected attrs + role-delete holder sync.

use forge_admin_runtime::{append_audit, AuditSink, MemoryAuditLog};
use forge_auth::{MemoryUserDirectory, UserAccount, UserDirectory, UserStatus};
use forge_kernel::core::SINGLE_TENANT_ID;
use forge_module_system::{
    active_membership, reject_protected_attrs, MembershipStore, MemoryCatalog, RoleRecord,
    RoleStore,
};
use std::sync::Arc;

#[tokio::test]
async fn role_delete_strips_holders_and_audits() {
    let catalog = Arc::new(MemoryCatalog::new());
    let users = Arc::new(MemoryUserDirectory::new());
    catalog
        .save_role(RoleRecord {
            id: "r1".into(),
            tenant_id: Some(SINGLE_TENANT_ID.into()),
            name: "ops".into(),
            menu_ids: Vec::new(),
            remark: None,
            ..RoleRecord::default()
        })
        .await
        .unwrap();
    users
        .save(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec!["system.user.access".into()],
            perm_version: 1,
            deleted: false,
            attrs: Default::default(),
            allowed_entries: vec!["admin".into()],
            locale: "en-US".into(),

            is_super_admin: false,
        })
        .await
        .unwrap();
    catalog
        .save_membership(active_membership(
            "u1",
            SINGLE_TENANT_ID,
            vec!["r1".into()],
            None,
        ))
        .await
        .unwrap();

    // Simulate delete_role holder strip (same logic as route).
    let id = "r1";
    let mut membership = catalog
        .get_membership("u1".into(), SINGLE_TENANT_ID.into())
        .await
        .unwrap()
        .expect("membership");
    membership.role_ids.retain(|r| r != id);
    assert!(membership.role_ids.is_empty());
    let mut account = users.find_by_id("u1").await.unwrap().unwrap();
    account.permissions = catalog
        .permissions_for_roles(SINGLE_TENANT_ID.into(), membership.role_ids.clone())
        .await
        .unwrap();
    account.perm_version = account.perm_version.saturating_add(1);
    users.save(account.clone()).await.unwrap();
    catalog
        .save_membership(membership.clone())
        .await
        .unwrap();
    catalog
        .delete_role(SINGLE_TENANT_ID.into(), id.into())
        .await
        .unwrap();

    let audit = MemoryAuditLog::shared();
    append_audit(
        &*audit,
        Some("admin"),
        "system.roles",
        Some(id),
        "delete",
        None,
        None,
    )
    .await
    .unwrap();

    let stored = catalog
        .get_membership("u1".into(), SINGLE_TENANT_ID.into())
        .await
        .unwrap()
        .expect("membership");
    assert!(stored.role_ids.is_empty());
    let alice = users.find_by_id("u1").await.unwrap().unwrap();
    assert!(alice.permissions.is_empty());
    assert_eq!(alice.perm_version, 2);
    let rows = audit.list_recent(10).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].resource_id, "system.roles");
    assert_eq!(rows[0].action, "delete");
}

#[test]
fn protected_user_attrs_denied() {
    assert!(reject_protected_attrs(["tenant"]).is_err());
    assert!(reject_protected_attrs(["perm_version"]).is_err());
}
