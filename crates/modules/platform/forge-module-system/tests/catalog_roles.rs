//! CatalogStore role surface: node-derived permissions, menu back-reference and
//! department cleanup (in-memory implementation).

use forge_module_system::{DataScope, MemoryCatalog, MenuRecord, RoleRecord, RoleStatus};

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
async fn permissions_derive_from_menu_nodes() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_menu(menu("orders", Some("orders.access")))
        .await
        .unwrap();
    catalog
        .save_menu(menu("orders.create", Some("orders.create")))
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r1".into(),
            name: "ops".into(),
            menu_ids: vec!["orders".into(), "orders.create".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        catalog
            .permissions_for_roles(
                forge_kernel::core::SINGLE_TENANT_ID.into(),
                vec!["r1".into()]
            )
            .await
            .unwrap(),
        vec!["orders.access".to_string(), "orders.create".to_string()]
    );
}

#[tokio::test]
async fn disabled_role_contributes_nothing() {
    let catalog = MemoryCatalog::new();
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
            status: RoleStatus::Disabled,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(catalog
        .permissions_for_roles(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            vec!["r1".into()]
        )
        .await
        .unwrap()
        .is_empty());
}

/// Permissions come from granted nodes only: a grant-less role resolves nothing
/// (the platform wildcard is the `is_super_admin` flag), and `roles_for_menu`
/// finds the carriers of a node.
#[tokio::test]
async fn grant_less_role_is_not_the_wildcard_and_roles_for_menu_works() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_menu(menu("orders", Some("orders.access")))
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "admin".into(),
            name: "Administrator".into(),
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
            data_scope: DataScope::Dept,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(catalog
        .permissions_for_roles(
            forge_kernel::core::SINGLE_TENANT_ID.into(),
            vec!["admin".into()]
        )
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        catalog
            .permissions_for_roles(
                forge_kernel::core::SINGLE_TENANT_ID.into(),
                vec!["r1".into()]
            )
            .await
            .unwrap(),
        vec!["orders.access".to_string()]
    );
    assert_eq!(
        catalog
            .roles_for_menu(forge_kernel::core::SINGLE_TENANT_ID.into(), "orders".into())
            .await
            .unwrap(),
        vec!["r1".to_string()]
    );
}

#[tokio::test]
async fn remove_dept_from_roles_updates_custom_scopes() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_role(RoleRecord {
            tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
            id: "r1".into(),
            name: "ops".into(),
            data_scope: DataScope::Custom,
            dept_ids: vec!["d1".into(), "d2".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        catalog.remove_dept_from_roles("d1".into()).await.unwrap(),
        vec!["r1".to_string()]
    );
    let role = catalog
        .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r1".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(role.dept_ids, vec!["d2".to_string()]);
}

use forge_module_system::*;
