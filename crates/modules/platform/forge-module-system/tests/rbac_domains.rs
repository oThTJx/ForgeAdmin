//! Identity domains on the RBAC store (design 2026-12-16 §6 / §9).
//!
//! One RBAC implementation, the domain is a parameter (`scope = deployment |
//! tenant`). A deployment row has no tenant, is invisible to every tenant-scoped
//! read, and may never be `builtin` (the only root is `is_super_admin`).

use forge_auth::{MemoryUserDirectory, UserAccount, UserDirectory, UserStatus};
use forge_kernel::core::{AttrMap, NoopSessionInvalidation};
use forge_module_system::authz_sync::{refresh_account_authz, refresh_membership};
use forge_module_system::{
    active_membership, ensure_platform_assignment_allowed, MembershipStatus, MembershipStore,
    MemoryCatalog, MemoryMembershipStore, MenuRecord, MenuStore, RoleRecord, RoleScope, RoleStore,
    UserTenantMembership, PLATFORM_ROLE_REQUIRES_PLATFORM_USER,
};

fn deployment_role(id: &str, name: &str) -> RoleRecord {
    RoleRecord {
        scope: RoleScope::Deployment,
        tenant_id: None,
        id: id.into(),
        name: name.into(),
        menu_ids: vec!["system.users".into()],
        ..RoleRecord::default()
    }
}

fn deployment_membership(user_id: &str, role_ids: &[&str]) -> UserTenantMembership {
    UserTenantMembership {
        user_id: user_id.into(),
        scope: RoleScope::Deployment,
        tenant_id: None,
        role_ids: role_ids.iter().map(|id| (*id).to_string()).collect(),
        status: MembershipStatus::Active,
        ..UserTenantMembership::default()
    }
}

#[tokio::test]
async fn deployment_role_survives_tenant_scoped_listing() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_role(deployment_role("platform.ops", "平台运营"))
        .await
        .unwrap();
    // A tenant-scoped read never sees the platform domain...
    assert!(catalog
        .list_roles("default".into())
        .await
        .unwrap()
        .is_empty());
    assert!(catalog
        .get_role("default".into(), "platform.ops".into())
        .await
        .unwrap()
        .is_none());
    // ...the deployment listing does.
    let platform = catalog.list_platform_roles().await.unwrap();
    assert_eq!(platform.len(), 1);
    assert_eq!(platform[0].id, "platform.ops");
    assert_eq!(platform[0].scope, RoleScope::Deployment);
    assert_eq!(platform[0].tenant_id, None);
}

#[tokio::test]
async fn deployment_builtin_role_is_rejected() {
    let catalog = MemoryCatalog::new();
    let mut role = deployment_role("platform.root", "平台根");
    role.builtin = true;
    assert!(catalog.save_role(role).await.is_err());
    // Nothing was written: a second root can never exist.
    assert!(catalog.list_all_roles().await.unwrap().is_empty());
}

#[tokio::test]
async fn tenant_role_without_tenant_is_rejected() {
    let catalog = MemoryCatalog::new();
    let role = RoleRecord {
        scope: RoleScope::Tenant,
        tenant_id: None,
        id: "orphan".into(),
        name: "孤儿角色".into(),
        ..RoleRecord::default()
    };
    assert!(catalog.save_role(role).await.is_err());
}

#[tokio::test]
async fn platform_role_for_user_with_tenant_membership_is_rejected() {
    // The user already lives in a tenant domain: granting deployment roles (or a
    // deployment membership) would make the login domain ambiguous.
    let existing = vec![active_membership("u1", "default", vec!["r1".into()], None)];
    let err = ensure_platform_assignment_allowed(RoleScope::Deployment, &existing).unwrap_err();
    assert_eq!(err, PLATFORM_ROLE_REQUIRES_PLATFORM_USER);
    // A tenant-domain assignment is unaffected by the rule.
    assert!(ensure_platform_assignment_allowed(RoleScope::Tenant, &existing).is_ok());

    // A platform user (no membership at all) accepts the assignment.
    assert!(ensure_platform_assignment_allowed(RoleScope::Deployment, &[]).is_ok());
    let platform_only = deployment_membership("u2", &["platform.ops"]);
    assert!(ensure_platform_assignment_allowed(RoleScope::Deployment, &[platform_only]).is_ok());
}

#[tokio::test]
async fn deployment_membership_is_invisible_to_tenant_reads() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_membership(deployment_membership("u1", &["platform.ops"]))
        .await
        .unwrap();
    // Tenant paths never return a deployment row...
    assert!(catalog
        .list_memberships_for_tenant("default".into())
        .await
        .unwrap()
        .is_empty());
    assert!(catalog
        .get_membership("u1".into(), "default".into())
        .await
        .unwrap()
        .is_none());
    // ...the platform paths do.
    let platform = catalog.get_platform_membership("u1".into()).await.unwrap();
    assert_eq!(
        platform.as_ref().map(|m| m.scope),
        Some(RoleScope::Deployment)
    );
    assert_eq!(platform.and_then(|m| m.tenant_id), None);
    assert_eq!(catalog.list_platform_memberships().await.unwrap().len(), 1);
    // A deployment membership always has no tenant.
    let mut wrong = deployment_membership("u2", &[]);
    wrong.tenant_id = Some("default".into());
    assert!(catalog.save_membership(wrong).await.is_err());
}

#[tokio::test]
async fn memory_membership_store_keeps_domains_apart() {
    let store = MemoryMembershipStore::new();
    store
        .save_membership(active_membership("u1", "default", vec!["r1".into()], None))
        .await
        .unwrap();
    store
        .save_membership(deployment_membership("u2", &["platform.ops"]))
        .await
        .unwrap();
    assert_eq!(
        store
            .list_memberships_for_user("u1".into())
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(store
        .get_platform_membership("u1".into())
        .await
        .unwrap()
        .is_none());
    assert_eq!(store.list_platform_memberships().await.unwrap().len(), 1);
    // The deployment row is addressable only through its own domain.
    assert!(store
        .get_membership("u2".into(), "default".into())
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn tenant_roles_are_unchanged() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_role(RoleRecord {
            scope: RoleScope::Tenant,
            tenant_id: Some("t1".into()),
            id: "t1-admin".into(),
            name: "Administrator".into(),
            builtin: true,
            ..RoleRecord::default()
        })
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            scope: RoleScope::Tenant,
            tenant_id: Some("t1".into()),
            id: "t1-ops".into(),
            name: "Operator".into(),
            ..RoleRecord::default()
        })
        .await
        .unwrap();
    assert_eq!(catalog.list_roles("t1".into()).await.unwrap().len(), 2);
    // Another tenant sees nothing, and the platform listing stays empty.
    assert!(catalog.list_roles("t2".into()).await.unwrap().is_empty());
    assert!(catalog.list_platform_roles().await.unwrap().is_empty());
    // A tenant builtin role is still the tenant wildcard.
    assert!(
        catalog
            .get_role("t1".into(), "t1-admin".into())
            .await
            .unwrap()
            .unwrap()
            .builtin
    );
    // Deleting through another tenant is a no-op.
    catalog
        .delete_role("t2".into(), "t1-ops".into())
        .await
        .unwrap();
    assert_eq!(catalog.list_roles("t1".into()).await.unwrap().len(), 2);
    catalog
        .delete_role("t1".into(), "t1-ops".into())
        .await
        .unwrap();
    assert_eq!(catalog.list_roles("t1".into()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn tenant_membership_still_round_trips() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_membership(active_membership("u1", "t1", vec!["t1-ops".into()], None))
        .await
        .unwrap();
    let row = catalog
        .get_membership("u1".into(), "t1".into())
        .await
        .unwrap()
        .expect("tenant membership");
    assert_eq!(row.scope, RoleScope::Tenant);
    assert_eq!(row.tenant_id.as_deref(), Some("t1"));
    assert!(catalog
        .get_platform_membership("u1".into())
        .await
        .unwrap()
        .is_none());
    catalog
        .delete_membership("u1".into(), "t1".into())
        .await
        .unwrap();
    assert!(catalog
        .list_memberships_for_user("u1".into())
        .await
        .unwrap()
        .is_empty());
}

fn account(id: &str) -> UserAccount {
    UserAccount {
        id: id.into(),
        username: id.into(),
        password: "x".into(),
        status: UserStatus::Active,
        permissions: vec![],
        perm_version: 1,
        deleted: false,
        attrs: AttrMap::new(),
        allowed_entries: vec![],
        locale: "zh-CN".into(),
        is_super_admin: false,
    }
}

#[tokio::test]
async fn deployment_role_contributes_permissions_without_tenant() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_menu(MenuRecord {
            id: "system.users".into(),
            title: "用户管理".into(),
            menu_type: "menu".into(),
            permission: Some("system.user.access".into()),
            enabled: true,
            ..MenuRecord::default()
        })
        .await
        .unwrap();
    catalog
        .save_role(deployment_role("platform.ops", "平台运营"))
        .await
        .unwrap();
    catalog
        .save_membership(deployment_membership("u1", &["platform.ops"]))
        .await
        .unwrap();
    let users = MemoryUserDirectory::new();
    users.save(account("u1")).await.unwrap();

    let membership = catalog
        .get_platform_membership("u1".into())
        .await
        .unwrap()
        .expect("deployment membership");
    let refreshed = refresh_membership(&catalog, &membership).await.unwrap();
    assert!(refreshed
        .permissions
        .iter()
        .any(|p| p == "system.user.access"));

    let inv = NoopSessionInvalidation;
    assert!(refresh_account_authz(&catalog, &users, &inv, "u1")
        .await
        .unwrap());
    let stored = users.find_by_id("u1".into()).await.unwrap().unwrap();
    assert!(stored
        .permissions
        .iter()
        .any(|p| p == "system.user.access"));
}
