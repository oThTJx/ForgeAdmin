//! W7-1: permission catalog is the source of truth; menu projection only
//! references catalog codes.

use forge_module_system::permission_catalog::{
    effective_permissions, permission_codes_for_menus, Permission, PermissionCatalog,
    StaticPermissionCatalog,
};
use forge_module_system::MenuRecord;

#[test]
fn codes_are_resource_dot_action_and_reject_uppercase() {
    assert!(Permission::new("mall.order.read", Default::default()).is_some());
    assert!(Permission::new("Mall.Order.Read", Default::default()).is_none());
    assert!(Permission::new("bare", Default::default()).is_none());
    assert!(Permission::new("", Default::default()).is_none());
    assert!(Permission::new("sys.user", Default::default()).is_none());
}

#[test]
fn catalog_reports_membership_without_touching_menus() {
    let catalog = StaticPermissionCatalog::new(vec![
        Permission::new("mall.order.read", Default::default()).unwrap(),
        Permission::new("mall.order.write", Default::default()).unwrap(),
    ]);
    assert!(catalog.has("mall.order.read"));
    assert!(!catalog.has("mall.order.refund"));
    assert_eq!(catalog.all().len(), 2);
}

#[test]
fn effective_is_the_intersection_and_never_amplifies() {
    let roles = vec!["mall.order.read".to_string(), "report.export".to_string()];
    // Ceiling grants only the read code: export must not leak through.
    let ceiling = vec!["mall.order.read".to_string()];
    let effective = effective_permissions(&roles, &ceiling);
    assert!(effective.contains("mall.order.read"));
    assert!(!effective.contains("report.export"));

    // A wildcard ceiling still cannot invent codes the role lacks.
    let wildcard = effective_permissions(&roles, &["*".to_string()]);
    assert_eq!(
        wildcard,
        roles
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    );

    // No role codes means nothing, regardless of ceiling breadth.
    assert!(effective_permissions(&[], &["*".to_string()]).is_empty());
}

#[test]
fn effective_works_for_renamed_menus_because_codes_are_independent() {
    // The menu that used to grant `mall.order.read` was renamed; the role and
    // the guard still agree on the catalog code alone.
    let effective = effective_permissions(
        &["mall.order.read".to_string()],
        &["mall.order.read".to_string()],
    );
    assert_eq!(
        effective.into_iter().collect::<Vec<_>>(),
        vec!["mall.order.read".to_string()]
    );
}

#[test]
fn role_codes_come_from_menu_permissions_not_menu_identity() {
    let mut page = MenuRecord {
        id: "menu-mall-orders".into(),
        menu_type: "page".into(),
        permission: Some("mall.order.read".into()),
        ..Default::default()
    };
    let button = MenuRecord {
        id: "menu-mall-orders-refund".into(),
        menu_type: "button".into(),
        permission: Some("mall.order.refund".into()),
        ..Default::default()
    };
    let dir = MenuRecord {
        id: "menu-mall".into(),
        menu_type: "dir".into(),
        permission: None,
        ..Default::default()
    };
    let selected = vec![
        "menu-mall-orders".to_string(),
        "menu-mall-orders-refund".to_string(),
        "menu-mall".to_string(),
    ];
    assert_eq!(
        permission_codes_for_menus(&selected, &[page.clone(), button.clone(), dir.clone()]),
        vec![
            "mall.order.read".to_string(),
            "mall.order.refund".to_string()
        ]
    );

    // Renaming / moving the menu does not change the granted codes.
    page.id = "menu-orders-renamed".into();
    page.title = "Orders (renamed)".into();
    let renamed_selection = vec![
        "menu-orders-renamed".to_string(),
        "menu-mall-orders-refund".to_string(),
    ];
    assert_eq!(
        permission_codes_for_menus(&renamed_selection, &[page, button]),
        vec![
            "mall.order.read".to_string(),
            "mall.order.refund".to_string()
        ]
    );
}
