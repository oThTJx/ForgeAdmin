//! Product-scoped menu filtering (design 2026-12-16 §5): the menu set is the
//! union of the product's granted applications, further bounded by the
//! product's explicit menu ceiling.

use forge_admin_runtime::ApplicationSurface;
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use forge_module_system::app_catalog::{filter_menus_by_apps, AppCatalog};
use forge_module_system::product_catalog::{Product, ProductMenuMode, ProductMenuScope};
use forge_module_system::MenuRecord;
use std::collections::BTreeSet;

fn surface(title: &str, home: &str, sort: i32) -> ApplicationSurface {
    ApplicationSurface {
        title: title.into(),
        title_i18n: Default::default(),
        icon: None,
        sort,
        home_path: home.into(),
        includes: Default::default(),
    }
}

fn app_catalog() -> AppCatalog {
    let descriptors = vec![
        ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
        ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
        ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ModuleDescriptor::new("forge.module.crm").module_kind(ModuleKind::App),
    ];
    let surfaces = vec![
        ("forge.module.system".into(), surface("platform", "/dashboard", 900)),
        ("forge.module.mall".into(), surface("mall", "/biz/mall", 10)),
        ("forge.module.cms".into(), surface("content", "/content/cms", 20)),
        ("forge.module.crm".into(), surface("crm", "/biz/crm/workbench", 30)),
    ];
    AppCatalog::build(&descriptors, &surfaces).expect("catalog")
}

fn menu(id: &str, owner: &str) -> MenuRecord {
    MenuRecord {
        id: id.into(),
        title: id.into(),
        menu_type: "menu".into(),
        path: Some(format!("/{id}")),
        component_key: Some(id.into()),
        owner_id: Some(owner.into()),
        enabled: true,
        ..Default::default()
    }
}

#[test]
fn product_union_keeps_only_its_applications() {
    let apps = app_catalog();
    let menus = vec![
        menu("mall.orders", "forge.module.mall"),
        menu("content.cms", "forge.module.cms"),
        menu("crm.customers", "forge.module.crm"),
        menu("dashboard", "forge.module.system"),
    ];
    let keys: BTreeSet<String> = ["forge.app.mall", "forge.app.cms"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let kept = filter_menus_by_apps(menus, &keys, &apps);
    let ids: BTreeSet<&str> = kept.iter().map(|menu| menu.id.as_str()).collect();
    assert_eq!(
        ids,
        BTreeSet::from(["mall.orders", "content.cms"]),
        "product scope keeps its applications only"
    );
}

#[test]
fn explicit_menu_ceiling_bounds_the_product() {
    let mut product = Product {
        id: "tenant.admin".into(),
        title: "Tenant admin".into(),
        apps: vec!["forge.app.platform".into()],
        ..Default::default()
    };
    assert!(product.allows_menu("forge.app.platform", "system.users"));
    product.menu_mode = ProductMenuMode::Explicit;
    product.menu_scope = vec![ProductMenuScope {
        app_key: "forge.app.platform".into(),
        menu_ids: vec!["system.users".into(), "system.roles".into()],
    }];
    assert!(product.allows_menu("forge.app.platform", "system.users"));
    assert!(!product.allows_menu("forge.app.platform", "system.tenants"));
    assert!(!product.allows_menu("forge.app.mall", "system.users"));
}

#[test]
fn explicit_scope_expands_ancestor_dirs() {
    use forge_module_system::menu_tree::authorized_menu_tree;
    use std::collections::HashMap;
    let dir = MenuRecord {
        id: "system".into(),
        title: "身份与权限".into(),
        menu_type: "dir".into(),
        enabled: true,
        ..Default::default()
    };
    let page = MenuRecord {
        id: "system.users".into(),
        title: "用户管理".into(),
        menu_type: "menu".into(),
        parent_id: Some("system".into()),
        path: Some("/system/users".into()),
        enabled: true,
        permission: Some("system.user.access".into()),
        ..Default::default()
    };
    let by_id: std::collections::HashMap<String, MenuRecord> = [dir.clone(), page.clone()]
        .into_iter()
        .map(|menu| (menu.id.clone(), menu))
        .collect();
    let product = Product {
        id: "tenant.admin".into(),
        title: "Tenant admin".into(),
        apps: vec!["forge.app.platform".into()],
        menu_mode: ProductMenuMode::Explicit,
        menu_scope: vec![ProductMenuScope {
            app_key: "forge.app.platform".into(),
            menu_ids: vec!["system.users".into()],
        }],
        ..Default::default()
    };
    let allowed = product.expanded_menu_ids(&by_id);
    assert!(allowed.contains("system"));
    assert!(allowed.contains("system.users"));

    let kept: Vec<MenuRecord> = by_id
        .values()
        .filter(|menu| allowed.contains(&menu.id))
        .cloned()
        .collect();
    let tree = authorized_menu_tree(
        &["system.user.access".to_string()],
        &allowed,
        false,
        kept,
    );
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].menu.id, "system");
    assert_eq!(tree[0].children[0].menu.id, "system.users");
}
