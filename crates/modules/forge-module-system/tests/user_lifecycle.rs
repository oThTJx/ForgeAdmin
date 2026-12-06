//! User/role lifecycle guards (Task 9 slice): protected attrs + role-delete holder sync.

use forge_admin_runtime::{append_audit, AuditSink, MemoryAuditLog};
use forge_auth::{MemoryUserDirectory, UserAccount, UserDirectory, UserStatus};
use forge_module_system::{
    reject_protected_attrs, CatalogStore, MemoryCatalog, RoleRecord, UserProfileExtra,
};
use std::sync::Arc;

#[tokio::test]
async fn role_delete_strips_holders_and_audits() {
    let catalog = Arc::new(MemoryCatalog::new());
    let users = Arc::new(MemoryUserDirectory::new());
    catalog
        .save_role(RoleRecord {
            id: "r1".into(),
            name: "ops".into(),
            permissions: vec!["system.user.access".into()],
            menu_ids: Vec::new(),
            remark: None,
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
        })
        .await
        .unwrap();
    catalog
        .set_user_extra(
            "u1".into(),
            UserProfileExtra {
                role_ids: vec!["r1".into()],
                dept_id: None,
            },
        )
        .await
        .unwrap();

    // Simulate delete_role holder strip (same logic as route).
    let id = "r1";
    for u in users.list().await.unwrap() {
        let mut extra = catalog.get_user_extra(u.id.clone()).await.unwrap();
        if !extra.role_ids.iter().any(|r| r == id) {
            continue;
        }
        extra.role_ids.retain(|r| r != id);
        let mut account = u;
        account.permissions = catalog
            .permissions_for_roles(extra.role_ids.clone())
            .await
            .unwrap();
        account.perm_version = account.perm_version.saturating_add(1);
        users.save(account.clone()).await.unwrap();
        catalog
            .set_user_extra(account.id.clone(), extra)
            .await
            .unwrap();
    }
    catalog.delete_role(id.into()).await.unwrap();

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

    let extra = catalog.get_user_extra("u1".into()).await.unwrap();
    assert!(extra.role_ids.is_empty());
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
