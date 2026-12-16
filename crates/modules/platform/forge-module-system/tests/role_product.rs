//! Role product ownership + system flag round-trip (in-memory implementation),
//! and the product-derived system role constructor (`role_product`).

use forge_module_system::{MemoryCatalog, RoleRecord, RoleScope, RoleStore};

#[tokio::test]
async fn system_role_round_trips_product_and_flag() {
    let catalog = MemoryCatalog::new();
    catalog
        .save_role(RoleRecord {
            id: "sys:p".into(),
            name: "P 管理员".into(),
            tenant_id: None,
            scope: RoleScope::Deployment,
            product_id: Some("p".into()),
            system: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let row = catalog
        .get_platform_role("sys:p".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.product_id.as_deref(), Some("p"));
    assert!(row.system);
}

/// Product-derived system roles: menu ceiling, deterministic ids and the
/// generated administrator role record.
mod system_role_constructor {
    use forge_admin_runtime::ApplicationSurface;
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use forge_module_system::app_catalog::AppCatalog;
    use forge_module_system::product_catalog::{
        HostedFeatures, Product, ProductMenuMode, ProductMenuScope,
    };
    use forge_module_system::role_product::{
        build_system_role, deployment_system_role_id, product_menus, system_role_display_name,
        tenant_system_role_id,
    };
    use forge_module_system::{DataScope, MenuRecord, RoleScope, RoleStatus};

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
            (
                "forge.module.system".into(),
                surface("platform", "/dashboard", 900),
            ),
            ("forge.module.mall".into(), surface("mall", "/biz/mall", 10)),
            (
                "forge.module.cms".into(),
                surface("content", "/content/cms", 20),
            ),
            (
                "forge.module.crm".into(),
                surface("crm", "/biz/crm/workbench", 30),
            ),
        ];
        AppCatalog::build(&descriptors, &surfaces).expect("catalog")
    }

    /// Catalog with a Hosted module (`distribution`, hosted by `mall`) next to
    /// the plain applications — used by the hosted-feature ceiling tests.
    fn app_catalog_with_hosted() -> (AppCatalog, HostedFeatures) {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.distribution")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ];
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("platform", "/dashboard", 900),
            ),
            ("forge.module.mall".into(), surface("mall", "/biz/mall", 10)),
        ];
        let apps = AppCatalog::build(&descriptors, &surfaces).expect("catalog");
        let hosted = HostedFeatures::build(&descriptors, &apps).expect("hosted features");
        assert!(
            hosted.enabled.contains("forge.module.distribution"),
            "fixture pins the static hosted-module source of truth"
        );
        (apps, hosted)
    }

    fn menu(
        id: &str,
        menu_type: &str,
        parent: Option<&str>,
        owner: Option<&str>,
    ) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            menu_type: menu_type.into(),
            path: Some(format!("/{id}")),
            component_key: (menu_type != "dir").then(|| id.to_string()),
            owner_id: owner.map(str::to_string),
            enabled: true,
            ..Default::default()
        }
    }

    fn explicit_product() -> Product {
        Product {
            id: "tenant.admin".into(),
            title: "租户管理".into(),
            apps: vec!["forge.app.platform".into()],
            menu_mode: ProductMenuMode::Explicit,
            menu_scope: vec![ProductMenuScope {
                app_key: "forge.app.platform".into(),
                menu_ids: vec!["system.users".into()],
            }],
            ..Default::default()
        }
    }

    #[test]
    fn explicit_product_menus_include_ancestors() {
        let apps = app_catalog();
        let menus = vec![
            menu("system", "dir", None, Some("forge.module.system")),
            menu("system.users", "menu", Some("system"), Some("forge.module.system")),
            menu("system.user.create", "button", Some("system.users"), Some("forge.module.system")),
            menu("system.roles", "menu", Some("system"), Some("forge.module.system")),
            menu("dashboard", "menu", None, Some("forge.module.system")),
        ];
        assert_eq!(
            product_menus(
                &explicit_product(),
                &apps,
                &HostedFeatures::default(),
                &menus
            ),
            vec!["system".to_string(), "system.users".to_string()],
            "explicit ceiling adds the ancestor dir and nothing else"
        );
    }

    #[test]
    fn explicit_mode_drops_ids_and_ancestors_missing_from_the_map() {
        let apps = app_catalog();
        let mut product = explicit_product();
        product.menu_scope = vec![ProductMenuScope {
            app_key: "forge.app.platform".into(),
            // `ghost.menu` does not exist; `system.users` has an ancestor
            // (`system.gone`) that is absent from the map.
            menu_ids: vec!["system.users".into(), "ghost.menu".into()],
        }];
        let menus = vec![
            menu(
                "system.users",
                "menu",
                Some("system.gone"),
                Some("forge.module.system"),
            ),
            menu("system", "dir", None, Some("forge.module.system")),
        ];
        assert_eq!(
            product_menus(&product, &apps, &HostedFeatures::default(), &menus),
            vec!["system.users".to_string()],
            "unknown scope id and unknown ancestor dir are dropped, not fatal"
        );
    }

    #[test]
    fn all_mode_menus_cover_every_product_app() {
        let apps = app_catalog();
        let menus = vec![
            menu("biz.mall", "dir", None, Some("forge.module.mall")),
            menu("mall.orders", "menu", Some("biz.mall"), Some("forge.module.mall")),
            // Owner-less button inherits the ancestor application (mall).
            menu("mall.orders.refund", "button", Some("mall.orders"), None),
            menu("content.cms", "menu", None, Some("forge.module.cms")),
            menu("content.cms.publish", "button", Some("content.cms"), None),
            // Outside the product: other application, platform, and an orphan.
            menu("crm.customers", "menu", None, Some("forge.module.crm")),
            menu("dashboard", "menu", None, Some("forge.module.system")),
            menu("orphan", "menu", None, None),
        ];
        let product = Product {
            id: "commerce.suite".into(),
            title: "商城".into(),
            apps: vec!["forge.app.mall".into(), "forge.app.cms".into()],
            ..Default::default()
        };
        assert_eq!(
            product_menus(&product, &apps, &HostedFeatures::default(), &menus),
            vec![
                "biz.mall".to_string(),
                "content.cms".to_string(),
                "content.cms.publish".to_string(),
                "mall.orders".to_string(),
                "mall.orders.refund".to_string(),
            ],
            "all mode keeps every menu/button/dir of the product applications only"
        );
    }

    #[test]
    fn all_mode_excludes_hosted_modules_the_product_does_not_install() {
        let (apps, hosted) = app_catalog_with_hosted();
        let menus = vec![
            menu("biz.mall", "dir", None, Some("forge.module.mall")),
            menu("mall.orders", "menu", Some("biz.mall"), Some("forge.module.mall")),
            // Hosted module sharing the mall application.
            menu(
                "dist.referrals",
                "menu",
                Some("biz.mall"),
                Some("forge.module.distribution"),
            ),
            // Owner-less button inherits the hosted module through its ancestor.
            menu("dist.payout", "button", Some("dist.referrals"), None),
        ];
        let mut product = Product {
            id: "commerce.suite".into(),
            title: "商城".into(),
            apps: vec!["forge.app.mall".into()],
            ..Default::default()
        };
        assert_eq!(
            product_menus(&product, &apps, &hosted, &menus),
            vec!["biz.mall".to_string(), "mall.orders".to_string()],
            "a hosted module outside `product.features` never enters the ceiling"
        );

        product.features = vec!["forge.module.distribution".into()];
        assert_eq!(
            product_menus(&product, &apps, &hosted, &menus),
            vec![
                "biz.mall".to_string(),
                "dist.payout".to_string(),
                "dist.referrals".to_string(),
                "mall.orders".to_string(),
            ],
            "installing the feature restores its menus, including inherited buttons"
        );
    }

    #[test]
    fn explicit_mode_excludes_hosted_modules_the_product_does_not_install() {
        let (apps, hosted) = app_catalog_with_hosted();
        let menus = vec![
            menu("biz.mall", "dir", None, Some("forge.module.mall")),
            menu(
                "dist.referrals",
                "menu",
                Some("biz.mall"),
                Some("forge.module.distribution"),
            ),
        ];
        let mut product = Product {
            id: "commerce.suite".into(),
            title: "商城".into(),
            apps: vec!["forge.app.mall".into()],
            menu_mode: ProductMenuMode::Explicit,
            menu_scope: vec![ProductMenuScope {
                app_key: "forge.app.mall".into(),
                menu_ids: vec!["dist.referrals".into()],
            }],
            ..Default::default()
        };
        assert_eq!(
            product_menus(&product, &apps, &hosted, &menus),
            vec!["biz.mall".to_string()],
            "only the structural ancestor survives; the hosted leaf is dropped"
        );

        product.features = vec!["forge.module.distribution".into()];
        assert_eq!(
            product_menus(&product, &apps, &hosted, &menus),
            vec!["biz.mall".to_string(), "dist.referrals".to_string()],
            "explicit mode keeps the hosted leaf once the feature is installed"
        );
    }

    #[test]
    fn display_name_avoids_domain_collision() {
        let product = Product {
            id: "commerce.suite".into(),
            title: "商城".into(),
            ..Default::default()
        };
        assert_eq!(
            system_role_display_name(&product, std::iter::empty()),
            "商城管理员"
        );
        let unrelated = ["运营管理员".to_string()];
        assert_eq!(
            system_role_display_name(&product, unrelated.iter().map(String::as_str)),
            "商城管理员"
        );
        let taken = ["商城管理员".to_string()];
        assert_eq!(
            system_role_display_name(&product, taken.iter().map(String::as_str)),
            "商城管理员 · commerce.suite",
            "a collision appends the stable product id suffix"
        );
    }

    #[test]
    fn system_role_ids_are_deterministic() {
        assert_eq!(deployment_system_role_id("commerce.suite"), "sys:commerce.suite");
        assert_eq!(
            tenant_system_role_id("t1", "commerce.suite"),
            "t1:sys:commerce.suite"
        );
    }

    #[test]
    fn build_system_role_stamps_domain_product_and_scope() {
        let product = Product {
            id: "commerce.suite".into(),
            title: "商城".into(),
            apps: vec!["forge.app.mall".into()],
            ..Default::default()
        };
        let role = build_system_role(
            RoleScope::Deployment,
            Some("ignored"),
            &product,
            vec!["mall.orders".to_string()],
            42,
        );
        assert_eq!(role.id, "sys:commerce.suite");
        assert_eq!(role.scope, RoleScope::Deployment);
        assert_eq!(role.tenant_id, None, "deployment role never carries a tenant");
        assert_eq!(role.product_id.as_deref(), Some("commerce.suite"));
        assert!(role.system);
        assert!(!role.builtin, "system role is not the tenant wildcard");
        assert_eq!(role.status, RoleStatus::Active);
        assert_eq!(role.data_scope, DataScope::SelfOnly);
        assert_eq!(role.sort, 0);
        assert_eq!(role.name, "商城管理员");
        assert_eq!(role.menu_ids, vec!["mall.orders".to_string()]);
        assert_eq!(role.dept_ids, Vec::<String>::new());
        assert_eq!((role.created_at, role.updated_at), (42, 42));

        let tenant = build_system_role(
            RoleScope::Tenant,
            Some("  t1  "),
            &product,
            Vec::new(),
            7,
        );
        assert_eq!(
            tenant.id, "t1:sys:commerce.suite",
            "the tenant id is trimmed into the primary key"
        );
        assert_eq!(tenant.scope, RoleScope::Tenant);
        assert_eq!(tenant.tenant_id.as_deref(), Some("t1"));
        assert!(tenant.system);
        assert!(!tenant.builtin);
        assert_eq!((tenant.created_at, tenant.updated_at), (7, 7));
    }

    #[test]
    #[should_panic(expected = "non-empty tenant id")]
    fn tenant_role_without_tenant_id_panics() {
        let product = Product {
            id: "commerce.suite".into(),
            title: "商城".into(),
            apps: vec!["forge.app.mall".into()],
            ..Default::default()
        };
        let _ = build_system_role(RoleScope::Tenant, None, &product, Vec::new(), 0);
    }

    #[test]
    #[should_panic(expected = "non-empty tenant id")]
    fn tenant_role_with_blank_tenant_id_panics() {
        let product = Product {
            id: "commerce.suite".into(),
            title: "商城".into(),
            apps: vec!["forge.app.mall".into()],
            ..Default::default()
        };
        let _ = build_system_role(RoleScope::Tenant, Some("   "), &product, Vec::new(), 0);
    }
}
