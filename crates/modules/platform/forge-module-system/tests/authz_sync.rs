//! Atomic permission/scope materialization and propagation helpers.

use forge_auth::{AuthResult, MemoryUserDirectory, UserAccount, UserDirectory, UserStatus};
use forge_kernel::core::{AttrMap, NoopSessionInvalidation, SessionInvalidation};
use forge_module_system::authz_sync::{
    apply_user_authz, builtin_role_ids, resolve_user_authz, resync_all_users, resync_menu_holders,
    resync_role_holders, super_admin_ids, ScopeAttrs,
};
use forge_module_system::{
    DataScope, MembershipStore, MemoryCatalog, MenuRecord, MenuStore, RoleRecord,
    RoleStatus, RoleStore, SCOPE_ATTR, SCOPE_DEPTS_ATTR,
};
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn user(id: &str, status: UserStatus) -> UserAccount {
    UserAccount {
        id: id.into(),
        username: id.into(),
        password: "x".into(),
        status,
        permissions: vec![],
        perm_version: 1,
        deleted: false,
        attrs: AttrMap::new(),
        allowed_entries: vec![],
        locale: "zh-CN".into(),
        is_super_admin: false,
    }
}

/// `UserDirectory` wrapper that counts `save` calls, delegating the rest.
struct CountingUsers {
    inner: Arc<MemoryUserDirectory>,
    saves: AtomicUsize,
}

impl CountingUsers {
    fn new(inner: Arc<MemoryUserDirectory>) -> Self {
        Self {
            inner,
            saves: AtomicUsize::new(0),
        }
    }

    fn saves(&self) -> usize {
        self.saves.load(Ordering::SeqCst)
    }
}

impl UserDirectory for CountingUsers {
    fn find_by_username(
        &self,
        username: &str,
    ) -> Pin<Box<dyn Future<Output = AuthResult<Option<UserAccount>>> + Send + '_>> {
        self.inner.find_by_username(username)
    }

    fn find_by_id(
        &self,
        id: &str,
    ) -> Pin<Box<dyn Future<Output = AuthResult<Option<UserAccount>>> + Send + '_>> {
        self.inner.find_by_id(id)
    }

    fn save(&self, user: UserAccount) -> Pin<Box<dyn Future<Output = AuthResult<()>> + Send + '_>> {
        self.saves.fetch_add(1, Ordering::SeqCst);
        self.inner.save(user)
    }

    fn list(&self) -> Pin<Box<dyn Future<Output = AuthResult<Vec<UserAccount>>> + Send + '_>> {
        self.inner.list()
    }
}

/// `SessionInvalidation` double that counts revocations.
#[derive(Default)]
struct CountingInv {
    revokes: AtomicUsize,
}

impl CountingInv {
    fn revokes(&self) -> usize {
        self.revokes.load(Ordering::SeqCst)
    }
}

impl SessionInvalidation for CountingInv {
    fn revoke_user_sessions<'a>(
        &'a self,
        _user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            self.revokes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    fn bump_perm_version<'a>(
        &'a self,
        _user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<u64, String>> + Send + 'a>> {
        Box::pin(async { Ok(0) })
    }
}

fn menu(id: &str, permission: Option<&str>) -> MenuRecord {
    MenuRecord {
        id: id.into(),
        title: id.into(),
        menu_type: "menu".into(),
        permission: permission.map(str::to_string),
        ..Default::default()
    }
}

#[tokio::test]
async fn apply_writes_permissions_scope_and_bumps_version_once() {
    let users = Arc::new(MemoryUserDirectory::new());
    users.upsert(user("u1", UserStatus::Active)).await.unwrap();
    let inv = NoopSessionInvalidation;
    let changed = apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        vec!["orders.access".into()],
        ScopeAttrs {
            data_scope: DataScope::Dept,
            dept_ids: vec![],
        },
    )
    .await
    .unwrap();
    assert!(changed);
    let saved = users.find_by_id("u1").await.unwrap().unwrap();
    assert_eq!(saved.permissions, vec!["orders.access".to_string()]);
    assert_eq!(saved.perm_version, 2);
    assert_eq!(saved.attrs.get(SCOPE_ATTR), Some("dept"));
    let again = apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        vec!["orders.access".into()],
        ScopeAttrs {
            data_scope: DataScope::Dept,
            dept_ids: vec![],
        },
    )
    .await
    .unwrap();
    assert!(!again);
    assert_eq!(
        users.find_by_id("u1").await.unwrap().unwrap().perm_version,
        2
    );
}

#[tokio::test]
async fn resolve_uses_role_nodes_and_scope() {
    let catalog = MemoryCatalog::shared();
    catalog
        .save_menu(MenuRecord {
            id: "orders".into(),
            title: "Orders".into(),
            menu_type: "menu".into(),
            permission: Some("orders.access".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r1".into(),
            name: "ops".into(),
            menu_ids: vec!["orders".into()],
            data_scope: DataScope::Custom,
            dept_ids: vec!["d1".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    let (perms, scope) = resolve_user_authz(catalog.as_ref(), forge_kernel::core::SINGLE_TENANT_ID, &["r1".into()])
        .await
        .unwrap();
    assert_eq!(perms, vec!["orders.access".to_string()]);
    assert_eq!(scope.data_scope, DataScope::Custom);
    assert_eq!(scope.dept_ids, vec!["d1".to_string()]);
}

#[tokio::test]
async fn role_resync_materializes_holders_once() {
    let catalog = MemoryCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    let inv = NoopSessionInvalidation;
    catalog
        .save_menu(menu("orders", Some("orders.access")))
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r1".into(),
            name: "ops".into(),
            menu_ids: vec!["orders".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    users.upsert(user("u1", UserStatus::Active)).await.unwrap();
    catalog
        .save_membership(forge_module_system::active_membership("u1", forge_kernel::core::SINGLE_TENANT_ID, vec!["r1".into()], None))
        .await
        .unwrap();
    users.upsert(user("u2", UserStatus::Active)).await.unwrap();

    assert_eq!(
        resync_role_holders(
            catalog.as_ref(),
            users.as_ref(),
            &inv,
            forge_kernel::core::SINGLE_TENANT_ID,
            "r1",
        )
            .await
            .unwrap(),
        1
    );
    let saved = users.find_by_id("u1").await.unwrap().unwrap();
    assert_eq!(saved.permissions, vec!["orders.access".to_string()]);
    assert_eq!(saved.perm_version, 2);
    assert!(users
        .find_by_id("u2")
        .await
        .unwrap()
        .unwrap()
        .permissions
        .is_empty());
    // Idempotent: nothing changed the second time.
    assert_eq!(
        resync_role_holders(
            catalog.as_ref(),
            users.as_ref(),
            &inv,
            forge_kernel::core::SINGLE_TENANT_ID,
            "r1",
        )
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn menu_resync_reaches_role_holders() {
    let catalog = MemoryCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    let inv = NoopSessionInvalidation;
    catalog
        .save_menu(menu("orders", Some("orders.access")))
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r1".into(),
            name: "ops".into(),
            menu_ids: vec!["orders".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    users.upsert(user("u1", UserStatus::Active)).await.unwrap();
    catalog
        .save_membership(forge_module_system::active_membership("u1", forge_kernel::core::SINGLE_TENANT_ID, vec!["r1".into()], None))
        .await
        .unwrap();

    assert_eq!(
        resync_menu_holders(catalog.as_ref(), users.as_ref(), &inv, "orders")
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        users.find_by_id("u1").await.unwrap().unwrap().permissions,
        vec!["orders.access".to_string()]
    );
}

#[tokio::test]
async fn full_resync_skips_inactive_users() {
    let catalog = MemoryCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    let inv = NoopSessionInvalidation;
    catalog
        .save_menu(menu("orders", Some("orders.access")))
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r1".into(),
            name: "ops".into(),
            menu_ids: vec!["orders".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    for (id, status) in [
        ("active", UserStatus::Active),
        ("disabled", UserStatus::Disabled),
    ] {
        users.upsert(user(id, status)).await.unwrap();
        catalog
            .save_membership(forge_module_system::active_membership(id, forge_kernel::core::SINGLE_TENANT_ID, vec!["r1".into()], None))
            .await
            .unwrap();
    }

    assert_eq!(
        resync_all_users(catalog.as_ref(), users.as_ref(), &inv)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        users
            .find_by_id("active")
            .await
            .unwrap()
            .unwrap()
            .permissions,
        vec!["orders.access".to_string()]
    );
    let disabled = users.find_by_id("disabled").await.unwrap().unwrap();
    assert!(disabled.permissions.is_empty());
    assert_eq!(disabled.perm_version, 1);
}

#[tokio::test]
async fn full_resync_keeps_direct_grants_of_role_less_accounts() {
    let catalog = MemoryCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    let inv = CountingInv::default();
    catalog
        .save_menu(menu("orders", Some("orders.access")))
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r1".into(),
            name: "ops".into(),
            menu_ids: vec!["orders".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    // Account without roles: keep its direct permission codes and scope.
    let mut direct = user("direct-grants", UserStatus::Active);
    direct.permissions = vec!["orders.access".into(), "orders.export".into()];
    direct.attrs.insert(SCOPE_ATTR, "dept");
    users.upsert(direct).await.unwrap();
    // A role holder is still re-materialized next to it.
    users
        .upsert(user("holder", UserStatus::Active))
        .await
        .unwrap();
    catalog
        .save_membership(forge_module_system::active_membership("holder", forge_kernel::core::SINGLE_TENANT_ID, vec!["r1".into()], None))
        .await
        .unwrap();

    assert_eq!(
        resync_all_users(catalog.as_ref(), users.as_ref(), &inv)
            .await
            .unwrap(),
        1
    );
    let kept = users.find_by_id("direct-grants").await.unwrap().unwrap();
    assert_eq!(
        kept.permissions,
        vec!["orders.access".to_string(), "orders.export".to_string()],
        "direct grants must not be stripped"
    );
    assert_eq!(kept.attrs.get(SCOPE_ATTR), Some("dept"), "scope untouched");
    assert_eq!(kept.perm_version, 1, "no write, no version bump");
    assert_eq!(
        users
            .find_by_id("holder")
            .await
            .unwrap()
            .unwrap()
            .permissions,
        vec!["orders.access".to_string()]
    );
    assert_eq!(inv.revokes(), 1, "only the re-materialized account revoked");

    // Idempotent: a second pass still leaves the role-less account alone.
    assert_eq!(
        resync_all_users(catalog.as_ref(), users.as_ref(), &inv)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn super_admins_are_active_holders_of_active_builtin_roles() {
    let catalog = MemoryCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "admin".into(),
            name: "admin".into(),
            builtin: true,
            ..Default::default()
        })
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "retired-admin".into(),
            name: "retired".into(),
            builtin: true,
            status: RoleStatus::Disabled,
            ..Default::default()
        })
        .await
        .unwrap();
    for id in ["root", "retired-holder", "plain"] {
        users.upsert(user(id, UserStatus::Active)).await.unwrap();
    }
    for (user_id, role_id) in [("root", "admin"), ("retired-holder", "retired-admin")] {
        catalog
            .save_membership(forge_module_system::active_membership(user_id, forge_kernel::core::SINGLE_TENANT_ID, vec![role_id.into()], None))
            .await
            .unwrap();
    }

    assert_eq!(
        super_admin_ids(catalog.as_ref(), users.as_ref())
            .await
            .unwrap(),
        vec!["root".to_string()]
    );
}

#[tokio::test]
async fn scope_only_change_rewrites_depts_and_clears_them() {
    let users = Arc::new(MemoryUserDirectory::new());
    users.upsert(user("u1", UserStatus::Active)).await.unwrap();
    let inv = NoopSessionInvalidation;
    let perms = vec!["orders.access".to_string()];

    assert!(apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        perms.clone(),
        ScopeAttrs {
            data_scope: DataScope::Dept,
            dept_ids: vec![],
        },
    )
    .await
    .unwrap());
    assert_eq!(
        users.find_by_id("u1").await.unwrap().unwrap().perm_version,
        2
    );

    // Permissions unchanged, scope only: Dept -> Custom(["d1"]).
    assert!(apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        perms.clone(),
        ScopeAttrs {
            data_scope: DataScope::Custom,
            dept_ids: vec!["d1".into()],
        },
    )
    .await
    .unwrap());
    let custom = users.find_by_id("u1").await.unwrap().unwrap();
    assert_eq!(custom.perm_version, 3);
    assert_eq!(custom.attrs.get(SCOPE_ATTR), Some("custom"));
    assert_eq!(custom.attrs.get(SCOPE_DEPTS_ATTR), Some("d1"));

    // Custom([]) drops the dept attr.
    assert!(apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        perms.clone(),
        ScopeAttrs {
            data_scope: DataScope::Custom,
            dept_ids: vec![],
        },
    )
    .await
    .unwrap());
    let cleared = users.find_by_id("u1").await.unwrap().unwrap();
    assert_eq!(cleared.perm_version, 4);
    assert_eq!(cleared.attrs.get(SCOPE_DEPTS_ATTR), None);

    // Repeating it is a no-op: no write, no bump.
    assert!(!apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        perms,
        ScopeAttrs {
            data_scope: DataScope::Custom,
            dept_ids: vec![],
        },
    )
    .await
    .unwrap());
    assert_eq!(
        users.find_by_id("u1").await.unwrap().unwrap().perm_version,
        4
    );
}

#[tokio::test]
async fn reordered_dept_ids_do_not_bump_version() {
    let users = Arc::new(MemoryUserDirectory::new());
    users.upsert(user("u1", UserStatus::Active)).await.unwrap();
    let inv = NoopSessionInvalidation;
    let perms = vec!["orders.access".to_string()];

    assert!(apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        perms.clone(),
        ScopeAttrs {
            data_scope: DataScope::Custom,
            dept_ids: vec!["d1".into(), "d2".into()],
        },
    )
    .await
    .unwrap());
    assert_eq!(
        users.find_by_id("u1").await.unwrap().unwrap().perm_version,
        2
    );

    // Same ids in a different order (plus a duplicate) is not a change.
    assert!(!apply_user_authz(
        users.as_ref(),
        &inv,
        "u1",
        perms,
        ScopeAttrs {
            data_scope: DataScope::Custom,
            dept_ids: vec!["d2".into(), "d1".into(), "d2".into()],
        },
    )
    .await
    .unwrap());
    let saved = users.find_by_id("u1").await.unwrap().unwrap();
    assert_eq!(saved.perm_version, 2);
    assert_eq!(saved.attrs.get(SCOPE_DEPTS_ATTR), Some("d1,d2"));
}

#[tokio::test]
async fn changed_path_saves_and_revokes_once() {
    let inner = Arc::new(MemoryUserDirectory::new());
    inner.upsert(user("u1", UserStatus::Active)).await.unwrap();
    let users = CountingUsers::new(inner);
    let inv = CountingInv::default();
    let scope = || ScopeAttrs {
        data_scope: DataScope::Dept,
        dept_ids: vec![],
    };

    assert!(
        apply_user_authz(&users, &inv, "u1", vec!["orders.access".into()], scope(),)
            .await
            .unwrap()
    );
    assert_eq!(users.saves(), 1);
    assert_eq!(inv.revokes(), 1);

    // Unchanged second call: no additional save, no additional revocation.
    assert!(
        !apply_user_authz(&users, &inv, "u1", vec!["orders.access".into()], scope(),)
            .await
            .unwrap()
    );
    assert_eq!(users.saves(), 1);
    assert_eq!(inv.revokes(), 1);
}

#[tokio::test]
async fn missing_user_is_a_noop() {
    let users = CountingUsers::new(Arc::new(MemoryUserDirectory::new()));
    let inv = CountingInv::default();

    assert!(!apply_user_authz(
        &users,
        &inv,
        "ghost",
        vec!["orders.access".into()],
        ScopeAttrs {
            data_scope: DataScope::Dept,
            dept_ids: vec![],
        },
    )
    .await
    .unwrap());
    assert_eq!(users.saves(), 0);
    assert_eq!(inv.revokes(), 0);
}

#[tokio::test]
async fn builtin_role_ids_returns_every_builtin_role() {
    let catalog = MemoryCatalog::shared();
    for (id, builtin, status) in [
        ("admin", true, RoleStatus::Active),
        ("retired-admin", true, RoleStatus::Disabled),
        ("ops", false, RoleStatus::Active),
    ] {
        catalog
            .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: id.into(),
                name: id.into(),
                builtin,
                status,
                ..Default::default()
            })
            .await
            .unwrap();
    }

    let expected: BTreeSet<String> = ["admin".to_string(), "retired-admin".to_string()]
        .into_iter()
        .collect();
    assert_eq!(builtin_role_ids(catalog.as_ref()).await.unwrap(), expected);
}

#[tokio::test]
async fn menu_resync_counts_user_with_two_roles_once() {
    let catalog = MemoryCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    let inv = NoopSessionInvalidation;
    catalog
        .save_menu(menu("orders", Some("orders.access")))
        .await
        .unwrap();
    for role_id in ["r1", "r2"] {
        catalog
            .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: role_id.into(),
                name: role_id.into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
    }
    users.upsert(user("u1", UserStatus::Active)).await.unwrap();
    catalog
        .save_membership(forge_module_system::active_membership("u1", forge_kernel::core::SINGLE_TENANT_ID, vec!["r1".into(), "r2".into()], None))
        .await
        .unwrap();

    assert_eq!(
        resync_menu_holders(catalog.as_ref(), users.as_ref(), &inv, "orders")
            .await
            .unwrap(),
        1
    );
    let saved = users.find_by_id("u1").await.unwrap().unwrap();
    assert_eq!(saved.permissions, vec!["orders.access".to_string()]);
    assert_eq!(saved.perm_version, 2);
}

#[tokio::test]
async fn role_resync_skips_disabled_holders() {
    let catalog = MemoryCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    let inv = NoopSessionInvalidation;
    catalog
        .save_menu(menu("orders", Some("orders.access")))
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r1".into(),
            name: "ops".into(),
            menu_ids: vec!["orders".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    for (id, status) in [
        ("active", UserStatus::Active),
        ("disabled", UserStatus::Disabled),
    ] {
        users.upsert(user(id, status)).await.unwrap();
        catalog
            .save_membership(forge_module_system::active_membership(id, forge_kernel::core::SINGLE_TENANT_ID, vec!["r1".into()], None))
            .await
            .unwrap();
    }

    assert_eq!(
        resync_role_holders(
            catalog.as_ref(),
            users.as_ref(),
            &inv,
            forge_kernel::core::SINGLE_TENANT_ID,
            "r1",
        )
            .await
            .unwrap(),
        1
    );
    let disabled = users.find_by_id("disabled").await.unwrap().unwrap();
    assert!(disabled.permissions.is_empty());
    assert_eq!(disabled.perm_version, 1);
}
