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

/// Product-derived system roles: menu ceiling, deterministic ids, the generated
/// administrator role record, and the save/delete derivation over the catalog.
mod product_system_roles {
    use forge_admin_runtime::ApplicationSurface;
    use forge_auth::MemoryUserDirectory;
    use forge_kernel::core::NoopSessionInvalidation;
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use forge_module_system::app_catalog::AppCatalog;
    use forge_module_system::platform_only_menus::validate_tenant_menu_grants;
    use forge_module_system::product_catalog::{
        HostedFeatures, Product, ProductCatalog, ProductMenuMode, ProductMenuScope,
    };
    use forge_module_system::role_product::{
        build_system_role, delete_product_roles, deployment_system_role_id, product_menus,
        sync_product_system_roles, sync_tenant_system_roles, system_role_display_name,
        tenant_system_role_id,
    };
    use forge_module_system::tenant_provision::provision_new_tenant;
    use forge_module_system::{
        DataScope, MembershipStore, MenuRecord, MenuStore, ProductStore, RoleRecord, RoleScope,
        RoleStatus, RoleStore, TenantRecord, TenantStatus, TenantStore, UserTenantMembership,
    };
    use forge_module_system::MemoryCatalog;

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
    fn explicit_product_menus_include_ancestors_and_the_button_subtree() {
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
            vec![
                "system".to_string(),
                "system.user.create".to_string(),
                "system.users".to_string()
            ],
            "explicit ceiling adds the ancestor dir and the page's button subtree"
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

    fn commerce() -> Product {
        Product {
            id: "commerce.suite".into(),
            title: "商城".into(),
            apps: vec!["forge.app.mall".into()],
            home_path: "/biz/mall".into(),
            ..Default::default()
        }
    }

    fn tenant(id: &str) -> TenantRecord {
        TenantRecord {
            id: id.into(),
            name: id.into(),
            status: TenantStatus::Active,
            description: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    /// Product saved in `catalog`, tenant `t1` assigned to it, with menus of the
    /// product's own application, a permission-bearing one and an outside menu.
    async fn saved_product(product: &Product) -> MemoryCatalog {
        let catalog = MemoryCatalog::new();
        catalog
            .save_menu(menu("biz.mall", "dir", None, Some("forge.module.mall")))
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                permission: Some("mall.order.access".into()),
                ..menu(
                    "mall.orders",
                    "menu",
                    Some("biz.mall"),
                    Some("forge.module.mall"),
                )
            })
            .await
            .unwrap();
        catalog
            .save_menu(menu("crm.customers", "menu", None, Some("forge.module.crm")))
            .await
            .unwrap();
        catalog
            .update_tenant_with_products(tenant("t1"), vec![product.id.clone()])
            .await
            .unwrap();
        catalog.upsert_product(product.clone()).await.unwrap();
        catalog
    }

    fn platform_membership(user_id: &str, role_ids: Vec<String>) -> UserTenantMembership {
        UserTenantMembership {
            user_id: user_id.into(),
            scope: RoleScope::Deployment,
            tenant_id: None,
            role_ids,
            ..Default::default()
        }
    }

    /// One tenant membership, read back after a sync.
    async fn holder(
        catalog: &MemoryCatalog,
        user_id: &str,
        tenant_id: &str,
    ) -> UserTenantMembership {
        catalog
            .get_membership(user_id.into(), tenant_id.into())
            .await
            .unwrap()
            .expect("membership")
    }

    #[tokio::test]
    async fn saving_a_product_materializes_system_roles() {
        let product = commerce();
        let catalog = saved_product(&product).await;
        let users = MemoryUserDirectory::new();
        let inv = NoopSessionInvalidation;
        // A hand-written platform role already owns the generated name.
        catalog
            .save_role(RoleRecord {
                id: "ops".into(),
                name: "商城管理员".into(),
                scope: RoleScope::Deployment,
                ..Default::default()
            })
            .await
            .unwrap();

        let written = sync_product_system_roles(
            &catalog,
            &users,
            &inv,
            &app_catalog(),
            &HostedFeatures::default(),
            &product,
        )
        .await
        .unwrap();
        assert_eq!(
            written, 2,
            "one deployment role plus one role for the assigned tenant"
        );

        let deployment = catalog
            .get_platform_role(deployment_system_role_id(&product.id))
            .await
            .unwrap()
            .expect("deployment system role");
        assert!(deployment.system);
        assert_eq!(deployment.product_id.as_deref(), Some(product.id.as_str()));
        assert_eq!(
            deployment.menu_ids,
            vec!["biz.mall".to_string(), "mall.orders".to_string()],
            "the ceiling is exactly the product application, outside menus never enter"
        );
        assert_eq!(
            deployment.name, "商城管理员 · commerce.suite",
            "a name collision keeps the readable base and appends the product id"
        );

        let tenant_role = catalog
            .get_role("t1".into(), tenant_system_role_id("t1", &product.id))
            .await
            .unwrap()
            .expect("tenant system role");
        assert!(tenant_role.system);
        assert_eq!(tenant_role.tenant_id.as_deref(), Some("t1"));
        assert_eq!(tenant_role.menu_ids, deployment.menu_ids);
        assert_eq!(
            tenant_role.name, "商城管理员",
            "the tenant domain has no collision, so it keeps the bare name"
        );
    }

    /// Product shipping the platform application: its explicit scope names the
    /// tenant admin surface *and* the platform-only one. The domain split lives in
    /// the derivation, not in the product definition.
    fn platform_product() -> Product {
        Product {
            id: "tenant.admin".into(),
            title: "租户管理".into(),
            apps: vec!["forge.app.platform".into()],
            menu_mode: ProductMenuMode::Explicit,
            menu_scope: vec![ProductMenuScope {
                app_key: "forge.app.platform".into(),
                menu_ids: vec![
                    "dashboard".into(),
                    "system.tenants".into(),
                    "system.users".into(),
                ],
            }],
            ..Default::default()
        }
    }

    /// The derived **tenant** role obeys the platform-only menu policy every
    /// hand-written tenant role write already goes through, while the deployment
    /// role keeps the full product ceiling.
    #[tokio::test]
    async fn tenant_system_role_drops_platform_only_menus() {
        let product = platform_product();
        let catalog = MemoryCatalog::new();
        for id in ["dashboard", "system.tenants", "system.users"] {
            catalog
                .save_menu(menu(id, "menu", None, Some("forge.module.system")))
                .await
                .unwrap();
        }
        catalog
            .update_tenant_with_products(tenant("t1"), vec![product.id.clone()])
            .await
            .unwrap();
        catalog.upsert_product(product.clone()).await.unwrap();

        sync_product_system_roles(
            &catalog,
            &MemoryUserDirectory::new(),
            &NoopSessionInvalidation,
            &app_catalog(),
            &HostedFeatures::default(),
            &product,
        )
        .await
        .unwrap();

        let deployment = catalog
            .get_platform_role(deployment_system_role_id(&product.id))
            .await
            .unwrap()
            .expect("deployment system role");
        assert_eq!(
            deployment.menu_ids,
            vec![
                "dashboard".to_string(),
                "system.tenants".to_string(),
                "system.users".to_string()
            ],
            "the deployment domain keeps the full product ceiling"
        );

        let tenant_role = catalog
            .get_role("t1".into(), tenant_system_role_id("t1", &product.id))
            .await
            .unwrap()
            .expect("tenant system role");
        assert_eq!(
            tenant_role.menu_ids,
            vec!["system.users".to_string()],
            "the tenant domain drops every platform-only node of the same ceiling"
        );
        assert!(
            validate_tenant_menu_grants(&tenant_role.menu_ids).is_ok(),
            "the derived tenant role must satisfy the console's own policy"
        );
    }

    /// The runtime defect this pins: `tenant.admin` configures pages only, so a
    /// page-only ceiling derived a tenant administrator holding no write code at
    /// all. A configured page now brings its button subtree into the ceiling, and
    /// the buttons' permission codes reach the derived tenant role.
    #[tokio::test]
    async fn explicit_page_scope_grants_the_button_permission_codes() {
        let mut product = explicit_product();
        product.menu_scope = vec![ProductMenuScope {
            app_key: "forge.app.platform".into(),
            menu_ids: vec!["system.users".into(), "system.roles".into()],
        }];
        let catalog = MemoryCatalog::new();
        catalog
            .save_menu(menu("system", "dir", None, Some("forge.module.system")))
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                permission: Some("system.user.access".into()),
                ..menu(
                    "system.users",
                    "menu",
                    Some("system"),
                    Some("forge.module.system"),
                )
            })
            .await
            .unwrap();
        // Owner-less buttons inherit the module through their ancestor.
        catalog
            .save_menu(MenuRecord {
                permission: Some("system.user.create".into()),
                ..menu("button:system.user.create", "button", Some("system.users"), None)
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                permission: Some("system.role.access".into()),
                ..menu(
                    "system.roles",
                    "menu",
                    Some("system"),
                    Some("forge.module.system"),
                )
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                permission: Some("system.role.update".into()),
                ..menu("button:system.role.update", "button", Some("system.roles"), None)
            })
            .await
            .unwrap();
        catalog
            .update_tenant_with_products(tenant("t1"), vec![product.id.clone()])
            .await
            .unwrap();
        catalog.upsert_product(product.clone()).await.unwrap();

        sync_product_system_roles(
            &catalog,
            &MemoryUserDirectory::new(),
            &NoopSessionInvalidation,
            &app_catalog(),
            &HostedFeatures::default(),
            &product,
        )
        .await
        .unwrap();

        let role = catalog
            .get_role("t1".into(), tenant_system_role_id("t1", &product.id))
            .await
            .unwrap()
            .expect("tenant system role");
        assert_eq!(
            role.menu_ids,
            vec![
                "button:system.role.update".to_string(),
                "button:system.user.create".to_string(),
                "system".to_string(),
                "system.roles".to_string(),
                "system.users".to_string()
            ],
            "the tenant ceiling carries the button subtree of every configured page"
        );
        let codes = catalog
            .permissions_for_roles("t1".into(), vec![role.id.clone()])
            .await
            .unwrap();
        assert!(
            codes.contains(&"system.user.create".to_string()),
            "the derived role grants the button's write code: {codes:?}"
        );
        assert!(
            codes.contains(&"system.role.update".to_string()),
            "the derived role grants the role editor's write code: {codes:?}"
        );
        assert!(
            validate_tenant_menu_grants(&role.menu_ids).is_ok(),
            "button nodes are not platform-only"
        );
    }

    #[tokio::test]
    async fn resync_keeps_created_at_and_follows_the_ceiling() {
        let product = commerce();
        let catalog = saved_product(&product).await;
        let users = MemoryUserDirectory::new();
        let inv = NoopSessionInvalidation;
        let apps = app_catalog();
        let hosted = HostedFeatures::default();
        let deployment_id = deployment_system_role_id(&product.id);

        sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
            .await
            .unwrap();
        let first = catalog
            .get_platform_role(deployment_id.clone())
            .await
            .unwrap()
            .unwrap();

        // A new menu of the product application widens the ceiling.
        catalog
            .save_menu(menu(
                "mall.refunds",
                "menu",
                Some("biz.mall"),
                Some("forge.module.mall"),
            ))
            .await
            .unwrap();
        assert_eq!(
            sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
                .await
                .unwrap(),
            2,
            "the deployment role and the assigned tenant's role both follow the ceiling"
        );
        let second = catalog
            .get_platform_role(deployment_id.clone())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            second.created_at, first.created_at,
            "a re-sync must not reset the age of the role"
        );
        assert_ne!(
            second, first,
            "the widened ceiling is a real write of the same row"
        );
        assert_eq!(
            second.menu_ids,
            vec![
                "biz.mall".to_string(),
                "mall.orders".to_string(),
                "mall.refunds".to_string()
            ]
        );

        assert_eq!(
            sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
                .await
                .unwrap(),
            0,
            "a re-sync that derives identical content is not a write"
        );
        let third = catalog
            .get_platform_role(deployment_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            third, second,
            "the no-op sync writes nothing: `updated_at` (and every other column) is untouched"
        );
    }

    #[tokio::test]
    async fn sync_trims_business_roles_to_the_ceiling() {
        let product = commerce();
        let catalog = saved_product(&product).await;
        for role in [
            RoleRecord {
                id: "t1-ops".into(),
                name: "运营".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("t1".into()),
                product_id: Some(product.id.clone()),
                menu_ids: vec![
                    "biz.mall".into(),
                    "crm.customers".into(),
                    "mall.orders".into(),
                ],
                ..Default::default()
            },
            RoleRecord {
                id: "platform-ops".into(),
                name: "平台运营".into(),
                scope: RoleScope::Deployment,
                product_id: Some(product.id.clone()),
                menu_ids: vec!["crm.customers".into()],
                ..Default::default()
            },
            RoleRecord {
                id: "legacy".into(),
                name: "历史角色".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("t1".into()),
                menu_ids: vec!["crm.customers".into()],
                ..Default::default()
            },
        ] {
            catalog.save_role(role).await.unwrap();
        }

        sync_product_system_roles(
            &catalog,
            &MemoryUserDirectory::new(),
            &NoopSessionInvalidation,
            &app_catalog(),
            &HostedFeatures::default(),
            &product,
        )
        .await
        .unwrap();

        let tenant_role = catalog
            .get_role("t1".into(), "t1-ops".into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            tenant_role.menu_ids,
            vec!["biz.mall".to_string(), "mall.orders".to_string()],
            "grants outside the ceiling are withdrawn, the rest keeps its order"
        );
        assert!(!tenant_role.system);
        assert_eq!(tenant_role.product_id.as_deref(), Some(product.id.as_str()));
        assert!(catalog
            .get_platform_role("platform-ops".into())
            .await
            .unwrap()
            .unwrap()
            .menu_ids
            .is_empty(), "a business role that loses every grant is emptied, not deleted");
        assert_eq!(
            catalog
                .get_role("t1".into(), "legacy".into())
                .await
                .unwrap()
                .unwrap()
                .menu_ids,
            vec!["crm.customers".to_string()],
            "a role outside the product is untouched"
        );
    }

    #[tokio::test]
    async fn resync_reaches_the_role_holders() {
        let product = commerce();
        let catalog = saved_product(&product).await;
        let users = MemoryUserDirectory::new();
        let inv = NoopSessionInvalidation;
        let apps = app_catalog();
        let hosted = HostedFeatures::default();
        let deployment_id = deployment_system_role_id(&product.id);

        sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
            .await
            .unwrap();
        catalog
            .save_membership(platform_membership("p1", vec![deployment_id.clone()]))
            .await
            .unwrap();
        catalog
            .save_menu(menu(
                "mall.orders.refund",
                "button",
                Some("mall.orders"),
                Some("forge.module.mall"),
            ))
            .await
            .unwrap();
        sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
            .await
            .unwrap();

        let membership = catalog
            .get_platform_membership("p1".into())
            .await
            .unwrap()
            .expect("membership");
        assert_eq!(membership.role_ids, vec![deployment_id]);
        assert_eq!(
            membership.permissions,
            vec!["mall.order.access".to_string()],
            "a widened ceiling is materialized onto the holder"
        );
    }

    /// The tenant domain has the same holder contract as the platform domain: a
    /// tenant membership holding `{tenant}:sys:{product}` follows the derivation —
    /// it is materialized on the first sync, follows a widening, loses the grants
    /// of a clawback, and is stripped (role and permissions) on product delete.
    #[tokio::test]
    async fn tenant_resync_reaches_the_role_holders() {
        let mut product = commerce();
        let catalog = saved_product(&product).await;
        let users = MemoryUserDirectory::new();
        let inv = NoopSessionInvalidation;
        let apps = app_catalog();
        let hosted = HostedFeatures::default();
        let tenant_id = "t1";
        let role_id = tenant_system_role_id(tenant_id, &product.id);
        catalog
            .save_membership(forge_module_system::active_membership(
                "u1",
                tenant_id,
                vec![role_id.clone()],
                None,
            ))
            .await
            .unwrap();

        sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
            .await
            .unwrap();
        assert_eq!(
            holder(&catalog, "u1", tenant_id).await.permissions,
            vec!["mall.order.access".to_string()],
            "the derived tenant role is materialized onto its holder"
        );

        // A permission-bearing node joins the ceiling: the holder follows.
        catalog
            .save_menu(MenuRecord {
                permission: Some("mall.refund.access".into()),
                ..menu(
                    "mall.orders.refund",
                    "button",
                    Some("mall.orders"),
                    Some("forge.module.mall"),
                )
            })
            .await
            .unwrap();
        sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
            .await
            .unwrap();
        assert_eq!(
            holder(&catalog, "u1", tenant_id).await.permissions,
            vec![
                "mall.order.access".to_string(),
                "mall.refund.access".to_string()
            ],
            "a widened ceiling reaches the tenant holder"
        );

        // Clawback: the product is narrowed to one permission-free page, so
        // every permission-bearing node (the page code and the button) leaves
        // the derived tenant role. Naming the application root would not claw
        // anything back: a configured node always brings its subtree.
        catalog
            .save_menu(menu(
                "mall.about",
                "menu",
                Some("biz.mall"),
                Some("forge.module.mall"),
            ))
            .await
            .unwrap();
        product.menu_mode = ProductMenuMode::Explicit;
        product.menu_scope = vec![ProductMenuScope {
            app_key: "forge.app.mall".into(),
            menu_ids: vec!["mall.about".into()],
        }];
        catalog.upsert_product(product.clone()).await.unwrap();
        sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
            .await
            .unwrap();
        assert_eq!(
            catalog
                .get_role(tenant_id.into(), role_id.clone())
                .await
                .unwrap()
                .expect("tenant system role")
                .menu_ids,
            vec!["biz.mall".to_string(), "mall.about".to_string()]
        );
        let after_clawback = holder(&catalog, "u1", tenant_id).await;
        assert!(
            after_clawback.permissions.is_empty(),
            "clawed-back grants must leave the holder: {:?}",
            after_clawback.permissions
        );
        assert_eq!(
            after_clawback.role_ids,
            vec![role_id.clone()],
            "the role itself stays while the tenant holds the product"
        );

        // Product delete strips the holder before dropping the row.
        assert_eq!(
            delete_product_roles(&catalog, &users, &inv, &product.id)
                .await
                .unwrap(),
            2
        );
        let after_delete = holder(&catalog, "u1", tenant_id).await;
        assert!(after_delete.role_ids.is_empty());
        assert!(after_delete.permissions.is_empty());
    }

    /// A tenant no longer assigned to the product loses the derived role: the
    /// ceiling it carries is a derivation of an assignment that is gone. Holders
    /// are stripped first, and the still-assigned tenant keeps its own role.
    #[tokio::test]
    async fn unassigned_tenant_loses_its_system_role() {
        let product = commerce();
        let catalog = saved_product(&product).await;
        let users = MemoryUserDirectory::new();
        let inv = NoopSessionInvalidation;
        let apps = app_catalog();
        let hosted = HostedFeatures::default();
        catalog
            .update_tenant_with_products(tenant("t2"), vec![product.id.clone()])
            .await
            .unwrap();
        // The holder is planted before the derivation exists, so the first sync
        // (which writes the role) is the one that materializes it.
        let t2_role = tenant_system_role_id("t2", &product.id);
        catalog
            .save_membership(forge_module_system::active_membership(
                "u2",
                "t2",
                vec![t2_role.clone()],
                None,
            ))
            .await
            .unwrap();
        sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
            .await
            .unwrap();
        assert_eq!(
            holder(&catalog, "u2", "t2").await.permissions,
            vec!["mall.order.access".to_string()],
            "fixture: t2's holder carries the derived grants"
        );

        // t2 is unassigned from the product; t1 keeps it.
        catalog
            .update_tenant_with_products(tenant("t2"), Vec::new())
            .await
            .unwrap();
        sync_product_system_roles(&catalog, &users, &inv, &apps, &hosted, &product)
            .await
            .unwrap();

        assert!(
            catalog
                .get_role("t2".into(), t2_role)
                .await
                .unwrap()
                .is_none(),
            "an unassigned tenant must not keep a derived role"
        );
        let holder = holder(&catalog, "u2", "t2").await;
        assert!(holder.role_ids.is_empty(), "the holder is stripped first");
        assert!(
            holder.permissions.is_empty(),
            "and no grant of the withdrawn role survives: {:?}",
            holder.permissions
        );
        assert!(
            catalog
                .get_role("t1".into(), tenant_system_role_id("t1", &product.id))
                .await
                .unwrap()
                .is_some(),
            "the still-assigned tenant keeps its role"
        );
        assert!(
            catalog
                .get_platform_role(deployment_system_role_id(&product.id))
                .await
                .unwrap()
                .is_some(),
            "the deployment role is not tenant-scoped and never withdrawn here"
        );
    }

    /// Deleting a product removes **every** role that references it — system and
    /// business, in both domains — because the product row is gone: such a role
    /// would keep granting its menus and could never be edited again. Holders are
    /// stripped before the row, and roles of another product (or product-less
    /// roles) survive.
    #[tokio::test]
    async fn deleting_a_product_drops_every_role_of_it() {
        let product = commerce();
        let other = Product {
            id: "content.suite".into(),
            title: "内容".into(),
            apps: vec!["forge.app.cms".into()],
            ..Default::default()
        };
        let catalog = saved_product(&product).await;
        catalog.upsert_product(other.clone()).await.unwrap();
        let users = MemoryUserDirectory::new();
        let inv = NoopSessionInvalidation;
        let deployment_id = deployment_system_role_id(&product.id);
        let tenant_system_id = tenant_system_role_id("t1", &product.id);

        // Holders are planted before the derivation so the first sync (which
        // writes the system roles) materializes their grants.
        catalog
            .save_membership(forge_module_system::active_membership(
                "u1",
                "t1",
                vec![tenant_system_id.clone(), "t1-ops".into()],
                None,
            ))
            .await
            .unwrap();
        catalog
            .save_membership(platform_membership(
                "p1",
                vec![deployment_id.clone(), "ops-console".into()],
            ))
            .await
            .unwrap();
        sync_product_system_roles(
            &catalog,
            &users,
            &inv,
            &app_catalog(),
            &HostedFeatures::default(),
            &product,
        )
        .await
        .unwrap();
        assert_eq!(
            holder(&catalog, "u1", "t1").await.permissions,
            vec!["mall.order.access".to_string()],
            "fixture: the tenant holder carries the derived grants"
        );

        // Business roles of the deleted product, one per domain, plus the rows
        // that must survive: another product's role and a product-less role.
        for role in [
            RoleRecord {
                id: "t1-ops".into(),
                name: "运营".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("t1".into()),
                product_id: Some(product.id.clone()),
                ..Default::default()
            },
            RoleRecord {
                id: "ops-console".into(),
                name: "控制台运营".into(),
                scope: RoleScope::Deployment,
                product_id: Some(product.id.clone()),
                ..Default::default()
            },
            RoleRecord {
                id: "t1-support".into(),
                name: "客服".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("t1".into()),
                ..Default::default()
            },
            RoleRecord {
                id: "t1-content".into(),
                name: "内容".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("t1".into()),
                product_id: Some(other.id.clone()),
                ..Default::default()
            },
        ] {
            catalog.save_role(role).await.unwrap();
        }

        assert_eq!(
            delete_product_roles(&catalog, &users, &inv, &product.id)
                .await
                .unwrap(),
            4,
            "both system roles and both business roles of the product"
        );
        assert!(catalog
            .get_platform_role(deployment_id.clone())
            .await
            .unwrap()
            .is_none());
        assert!(catalog
            .get_role("t1".into(), tenant_system_id)
            .await
            .unwrap()
            .is_none());
        assert!(
            catalog
                .get_platform_role("ops-console".into())
                .await
                .unwrap()
                .is_none(),
            "a deployment business role of the deleted product goes too"
        );
        assert!(
            catalog
                .get_role("t1".into(), "t1-ops".into())
                .await
                .unwrap()
                .is_none(),
            "a tenant business role of the deleted product goes too"
        );
        assert!(
            catalog
                .get_platform_membership("p1".into())
                .await
                .unwrap()
                .expect("membership")
                .role_ids
                .is_empty(),
            "no dangling assignment survives the deleted roles"
        );
        let after = holder(&catalog, "u1", "t1").await;
        assert!(
            after.role_ids.is_empty(),
            "the tenant holder is stripped first: {:?}",
            after.role_ids
        );
        assert!(
            after.permissions.is_empty(),
            "and no grant of the withdrawn roles survives: {:?}",
            after.permissions
        );
        assert!(
            catalog
                .get_role("t1".into(), "t1-support".into())
                .await
                .unwrap()
                .is_some(),
            "a product-less role is not this path's business"
        );
        assert!(
            catalog
                .get_role("t1".into(), "t1-content".into())
                .await
                .unwrap()
                .is_some(),
            "a role of another product stays"
        );
    }

    /// Product catalogue the tenant sync resolves its assignment against.
    fn product_catalog(products: Vec<Product>) -> ProductCatalog {
        ProductCatalog::build(products, &app_catalog()).expect("products")
    }

    async fn tenant_sync(
        catalog: &MemoryCatalog,
        products: &ProductCatalog,
        tenant_id: &str,
        product_ids: &[String],
    ) -> Result<usize, String> {
        sync_tenant_system_roles(
            catalog,
            &MemoryUserDirectory::new(),
            &NoopSessionInvalidation,
            &app_catalog(),
            &HostedFeatures::default(),
            products,
            tenant_id,
            product_ids,
        )
        .await
    }

    /// Provisioning issues **no** role row: the tenant administrator is the
    /// product-derived system role, and the bootstrap membership carries no role
    /// id.
    #[tokio::test]
    async fn new_tenant_has_no_role_row() {
        let catalog = MemoryCatalog::new();
        let provisioned =
            provision_new_tenant(&catalog, tenant("t1"), Vec::new(), Some("u1".into()))
                .await
                .unwrap();
        assert!(
            catalog.list_roles("t1".into()).await.unwrap().is_empty(),
            "a tenant create issues no role row"
        );
        let membership = provisioned
            .bootstrap_membership
            .expect("bootstrap membership");
        assert!(
            membership.role_ids.is_empty(),
            "the bootstrap administrator gets no role id from provisioning"
        );
        assert!(membership.permissions.is_empty());
    }

    #[tokio::test]
    async fn tenant_sync_creates_a_system_role_per_assigned_product() {
        let product = commerce();
        let catalog = saved_product(&product).await;
        let products = product_catalog(vec![product.clone()]);

        assert_eq!(
            tenant_sync(&catalog, &products, "t1", &[product.id.clone()])
                .await
                .unwrap(),
            1
        );

        let role = catalog
            .get_role("t1".into(), tenant_system_role_id("t1", &product.id))
            .await
            .unwrap()
            .expect("tenant system role");
        assert!(role.system);
        assert_eq!(role.tenant_id.as_deref(), Some("t1"));
        assert_eq!(role.product_id.as_deref(), Some(product.id.as_str()));
        assert_eq!(
            role.menu_ids,
            vec!["biz.mall".to_string(), "mall.orders".to_string()],
            "the derived tenant role carries the product ceiling"
        );
        assert_eq!(role.name, "商城管理员");
        assert!(
            catalog
                .get_platform_role(deployment_system_role_id(&product.id))
                .await
                .unwrap()
                .is_none(),
            "the tenant sync never writes the deployment domain"
        );
    }

    #[tokio::test]
    async fn tenant_sync_is_add_only_and_idempotent() {
        let commerce = commerce();
        let content = Product {
            id: "content.suite".into(),
            title: "内容".into(),
            apps: vec!["forge.app.cms".into()],
            ..Default::default()
        };
        let catalog = saved_product(&commerce).await;
        let assigned = vec![commerce.id.clone(), content.id.clone()];
        catalog
            .update_tenant_with_products(tenant("t1"), assigned.clone())
            .await
            .unwrap();
        let products = product_catalog(vec![commerce.clone(), content.clone()]);

        assert_eq!(
            tenant_sync(&catalog, &products, "t1", &assigned)
                .await
                .unwrap(),
            2,
            "one role per assigned product"
        );
        let commerce_id = tenant_system_role_id("t1", &commerce.id);
        let first = catalog
            .get_role("t1".into(), commerce_id.clone())
            .await
            .unwrap()
            .expect("tenant system role");
        assert_eq!(
            tenant_sync(&catalog, &products, "t1", &assigned)
                .await
                .unwrap(),
            0,
            "an identical re-run writes nothing"
        );
        assert_eq!(
            catalog
                .get_role("t1".into(), commerce_id.clone())
                .await
                .unwrap(),
            Some(first),
            "nor does it bump `created_at`/`updated_at`"
        );

        // The tenant loses `commerce.suite`: the sync is add-only, so its role
        // stays until the unassignment cascade removes it.
        assert_eq!(
            tenant_sync(&catalog, &products, "t1", &[content.id.clone()])
                .await
                .unwrap(),
            0
        );
        assert!(catalog
            .get_role("t1".into(), commerce_id)
            .await
            .unwrap()
            .is_some());
        assert!(catalog
            .get_role("t1".into(), tenant_system_role_id("t1", &content.id))
            .await
            .unwrap()
            .is_some());
    }

    /// The name island is the tenant's own role set — a hand-written role owning
    /// the readable name pushes every colliding product role to the id suffix,
    /// and a second product of the same title collides with the first.
    #[tokio::test]
    async fn tenant_sync_resolves_names_inside_the_tenant_island() {
        let commerce = commerce();
        let sibling = Product {
            id: "commerce.pro".into(),
            title: "商城".into(),
            apps: vec!["forge.app.cms".into()],
            ..Default::default()
        };
        let catalog = saved_product(&commerce).await;
        catalog
            .save_role(RoleRecord {
                id: "t1-ops".into(),
                name: "商城管理员".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("t1".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let products = product_catalog(vec![commerce.clone(), sibling.clone()]);

        assert_eq!(
            tenant_sync(
                &catalog,
                &products,
                "t1",
                &[commerce.id.clone(), sibling.id.clone()]
            )
            .await
            .unwrap(),
            2
        );
        for (product_id, expected) in [
            ("commerce.pro", "商城管理员 · commerce.pro"),
            ("commerce.suite", "商城管理员 · commerce.suite"),
        ] {
            assert_eq!(
                catalog
                    .get_role("t1".into(), tenant_system_role_id("t1", product_id))
                    .await
                    .unwrap()
                    .expect("tenant system role")
                    .name,
                expected
            );
        }
        assert_eq!(
            catalog
                .get_role("t1".into(), "t1-ops".into())
                .await
                .unwrap()
                .expect("business role")
                .name,
            "商城管理员",
            "the hand-written role keeps the name it owns"
        );
    }

    /// A newcomer never steals a stable name: a product drops only its own
    /// current name from the competition, so the role that already owns the bare
    /// name keeps it (no rewrite) and the newcomer takes the id suffix — the
    /// product-save rule, applied inside the tenant island.
    #[tokio::test]
    async fn tenant_sync_keeps_an_existing_bare_name_against_a_newcomer() {
        let incumbent = commerce();
        let newcomer = Product {
            id: "commerce.alpha".into(),
            title: "商城".into(),
            apps: vec!["forge.app.cms".into()],
            ..Default::default()
        };
        let catalog = saved_product(&incumbent).await;
        let products = product_catalog(vec![incumbent.clone(), newcomer.clone()]);
        assert_eq!(
            tenant_sync(&catalog, &products, "t1", &[incumbent.id.clone()])
                .await
                .unwrap(),
            1
        );
        let incumbent_role_id = tenant_system_role_id("t1", &incumbent.id);
        let stable = catalog
            .get_role("t1".into(), incumbent_role_id.clone())
            .await
            .unwrap()
            .expect("incumbent role");
        assert_eq!(stable.name, "商城管理员");

        // `commerce.alpha` sorts before `commerce.suite`: the newcomer is
        // resolved first, yet the existing row must not lose its bare name.
        assert_eq!(
            tenant_sync(
                &catalog,
                &products,
                "t1",
                &[incumbent.id.clone(), newcomer.id.clone()]
            )
            .await
            .unwrap(),
            1,
            "only the newcomer is written"
        );
        assert_eq!(
            catalog
                .get_role("t1".into(), incumbent_role_id)
                .await
                .unwrap()
                .expect("incumbent role"),
            stable,
            "the stable role keeps its bare name and its timestamps"
        );
        assert_eq!(
            catalog
                .get_role("t1".into(), tenant_system_role_id("t1", &newcomer.id))
                .await
                .unwrap()
                .expect("newcomer role")
                .name,
            "商城管理员 · commerce.alpha"
        );
    }

    /// An assignment naming a product outside the catalog is an error, and the
    /// whole assignment is resolved before the first write: the known product of
    /// the same call is not written either.
    #[tokio::test]
    async fn tenant_sync_rejects_an_unknown_product_before_writing() {
        let product = commerce();
        let catalog = saved_product(&product).await;
        let products = product_catalog(vec![product.clone()]);

        let err = tenant_sync(
            &catalog,
            &products,
            "t1",
            &[product.id.clone(), "ghost.product".into()],
        )
        .await
        .unwrap_err();
        assert!(err.contains("ghost.product"), "{err}");
        assert!(
            catalog.list_roles("t1".into()).await.unwrap().is_empty(),
            "no role is written when the assignment does not resolve"
        );
    }

    /// The tenant sync derives the **tenant** ceiling: platform-only nodes of the
    /// product never reach a tenant role, exactly as on the product save.
    #[tokio::test]
    async fn tenant_sync_drops_platform_only_menus() {
        let product = platform_product();
        let catalog = MemoryCatalog::new();
        for id in ["dashboard", "system.tenants", "system.users"] {
            catalog
                .save_menu(menu(id, "menu", None, Some("forge.module.system")))
                .await
                .unwrap();
        }
        catalog
            .update_tenant_with_products(tenant("t1"), vec![product.id.clone()])
            .await
            .unwrap();
        let products = product_catalog(vec![product.clone()]);

        assert_eq!(
            tenant_sync(&catalog, &products, "t1", &[product.id.clone()])
                .await
                .unwrap(),
            1
        );
        let role = catalog
            .get_role("t1".into(), tenant_system_role_id("t1", &product.id))
            .await
            .unwrap()
            .expect("tenant system role");
        assert_eq!(role.menu_ids, vec!["system.users".to_string()]);
        assert!(
            validate_tenant_menu_grants(&role.menu_ids).is_ok(),
            "the derived tenant role must satisfy the console's own policy"
        );
    }
}

/// Product entry resolution (design §7): the `product_id` union of the roles a
/// membership actually lists, inside one identity domain. Builtin roles and
/// roles outside any product contribute nothing; sessions / super-admin
/// expansion / the tenant assignment intersection are the caller's policy.
mod role_product_ids_resolution {
    use std::collections::BTreeSet;

    use forge_module_system::role_product::role_product_ids;
    use forge_module_system::{
        active_membership, MembershipStatus, MembershipStore, MemoryCatalog, RoleRecord, RoleScope,
        RoleStatus, RoleStore, UserTenantMembership,
    };

    fn tenant_role(id: &str, tenant_id: &str, product: Option<&str>) -> RoleRecord {
        RoleRecord {
            id: id.into(),
            scope: RoleScope::Tenant,
            tenant_id: Some(tenant_id.into()),
            product_id: product.map(str::to_string),
            name: id.into(),
            ..Default::default()
        }
    }

    fn deployment_role(id: &str, product: Option<&str>) -> RoleRecord {
        RoleRecord {
            id: id.into(),
            scope: RoleScope::Deployment,
            product_id: product.map(str::to_string),
            system: product.is_some(),
            name: id.into(),
            ..Default::default()
        }
    }

    async fn save_roles(catalog: &MemoryCatalog, roles: Vec<RoleRecord>) {
        for role in roles {
            catalog.save_role(role).await.unwrap();
        }
    }

    fn ids(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn deployment_membership(user_id: &str, role_ids: &[&str]) -> UserTenantMembership {
        UserTenantMembership {
            user_id: user_id.into(),
            scope: RoleScope::Deployment,
            tenant_id: None,
            role_ids: role_ids.iter().map(|id| id.to_string()).collect(),
            status: MembershipStatus::Active,
            ..Default::default()
        }
    }

    /// A system role of product `a` plus a business role of product `b` yields
    /// both; a role of the same tenant the membership does not list, a foreign
    /// tenant's role, and a disabled role yield nothing.
    #[tokio::test]
    async fn role_products_union_from_membership_roles() {
        let catalog = MemoryCatalog::new();
        save_roles(
            &catalog,
            vec![
                RoleRecord {
                    system: true,
                    ..tenant_role("t1:sys:a", "t1", Some("a"))
                },
                tenant_role("t1-biz", "t1", Some("b")),
                tenant_role("t1-unheld", "t1", Some("c")),
                tenant_role("t2-foreign", "t2", Some("d")),
                RoleRecord {
                    status: RoleStatus::Disabled,
                    ..tenant_role("t1-slept", "t1", Some("e"))
                },
            ],
        )
        .await;
        catalog
            .save_membership(active_membership(
                "u1",
                "t1",
                vec![
                    "t1:sys:a".into(),
                    "t1-biz".into(),
                    "t1-slept".into(),
                    "t2-foreign".into(),
                ],
                None,
            ))
            .await
            .unwrap();

        assert_eq!(
            role_product_ids(&catalog, "u1", Some("t1")).await.unwrap(),
            ids(&["a", "b"])
        );
    }

    /// A role without `product_id` never widens the entry set: a product
    /// license is the role's product, not a wildcard.
    #[tokio::test]
    async fn roles_without_product_contribute_nothing() {
        let catalog = MemoryCatalog::new();
        save_roles(
            &catalog,
            vec![
                tenant_role("no-product", "t1", None),
                tenant_role("t1-bare", "t1", None),
            ],
        )
        .await;
        catalog
            .save_membership(active_membership(
                "u1",
                "t1",
                vec!["no-product".into(), "t1-bare".into()],
                None,
            ))
            .await
            .unwrap();

        assert!(role_product_ids(&catalog, "u1", Some("t1"))
            .await
            .unwrap()
            .is_empty());
    }

    /// A disabled membership grants nothing even though it still lists the role,
    /// and so does a user without a membership at all — both domains.
    #[tokio::test]
    async fn inactive_membership_yields_no_products() {
        let catalog = MemoryCatalog::new();
        save_roles(
            &catalog,
            vec![
                tenant_role("t1-biz", "t1", Some("a")),
                deployment_role("sys:b", Some("b")),
            ],
        )
        .await;
        let mut tenant_row = active_membership("u1", "t1", vec!["t1-biz".into()], None);
        tenant_row.status = MembershipStatus::Disabled;
        catalog.save_membership(tenant_row).await.unwrap();
        let mut deployment_row = deployment_membership("root", &["sys:b"]);
        deployment_row.status = MembershipStatus::Disabled;
        catalog.save_membership(deployment_row).await.unwrap();

        assert!(
            role_product_ids(&catalog, "u1", Some("t1"))
                .await
                .unwrap()
                .is_empty(),
            "a disabled tenant membership still lists the role but grants nothing"
        );
        assert!(
            role_product_ids(&catalog, "root", None)
                .await
                .unwrap()
                .is_empty(),
            "the deployment domain applies the same membership rule"
        );
        assert!(
            role_product_ids(&catalog, "nobody", Some("t1"))
                .await
                .unwrap()
                .is_empty(),
            "no membership, no products"
        );
        assert!(
            role_product_ids(&catalog, "nobody", None)
                .await
                .unwrap()
                .is_empty(),
            "no platform membership, no products"
        );
    }

    /// Deployment path: the platform membership's role ids over the deployment
    /// role set; tenant roles never leak into it and an empty tenant id never
    /// falls back to the deployment domain.
    #[tokio::test]
    async fn deployment_products_follow_the_platform_membership_roles() {
        let catalog = MemoryCatalog::new();
        save_roles(
            &catalog,
            vec![
                deployment_role("sys:a", Some("a")),
                deployment_role("sys:b", Some("b")),
                deployment_role("deploy-plain", None),
                deployment_role("deploy-unheld", Some("c")),
                tenant_role("t1-biz", "t1", Some("d")),
            ],
        )
        .await;
        catalog
            .save_membership(deployment_membership(
                "root",
                &["sys:a", "sys:b", "deploy-plain"],
            ))
            .await
            .unwrap();

        assert_eq!(
            role_product_ids(&catalog, "root", None).await.unwrap(),
            ids(&["a", "b"])
        );
        assert_eq!(
            role_product_ids(&catalog, "root", Some("t1"))
                .await
                .unwrap(),
            ids(&[]),
            "a deployment user has no tenant membership, so the tenant path is empty"
        );
        assert_eq!(
            role_product_ids(&catalog, "root", Some("  "))
                .await
                .unwrap(),
            ids(&[]),
            "a blank tenant id fails closed instead of widening to the deployment domain"
        );
    }
}

mod empty_role_maintenance_grant {
    use forge_module_system::product_catalog::{Product, ProductMenuMode, ProductMenuScope};
    use forge_module_system::role_product::maintenance_menus_for_empty_deployment_role;
    use forge_module_system::{MenuRecord, RoleRecord, RoleScope};

    fn menu(id: &str) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            title: id.into(),
            menu_type: "menu".into(),
            enabled: true,
            ..MenuRecord::default()
        }
    }

    fn explicit(id: &str, menus: &[&str]) -> Product {
        Product {
            id: id.into(),
            title: id.into(),
            apps: vec!["forge.app.test".into()],
            menu_mode: ProductMenuMode::Explicit,
            menu_scope: vec![ProductMenuScope {
                app_key: "forge.app.test".into(),
                menu_ids: menus.iter().map(|m| (*m).into()).collect(),
            }],
            ..Product::default()
        }
    }

    #[test]
    fn explicit_product_fills_empty_business_role() {
        let product = explicit("suite", &["biz.new"]);
        let role = RoleRecord {
            scope: RoleScope::Deployment,
            product_id: Some("suite".into()),
            menu_ids: Vec::new(),
            ..RoleRecord::default()
        };
        let granted =
            maintenance_menus_for_empty_deployment_role(&role, Some(&product), &[menu("biz.new")])
                .expect("explicit ceiling");
        assert_eq!(granted, vec!["biz.new".to_string()]);
    }

    #[test]
    fn system_all_mode_and_missing_product_are_skipped() {
        let product = explicit("suite", &["biz.new"]);
        let menus = [menu("biz.new")];
        let system = RoleRecord {
            scope: RoleScope::Deployment,
            product_id: Some("suite".into()),
            system: true,
            menu_ids: Vec::new(),
            ..RoleRecord::default()
        };
        assert!(maintenance_menus_for_empty_deployment_role(&system, Some(&product), &menus).is_none());

        let orphan = RoleRecord {
            scope: RoleScope::Deployment,
            product_id: None,
            menu_ids: Vec::new(),
            ..RoleRecord::default()
        };
        assert!(maintenance_menus_for_empty_deployment_role(&orphan, Some(&product), &menus).is_none());

        let all_mode = Product {
            menu_mode: ProductMenuMode::All,
            ..explicit("suite", &["biz.new"])
        };
        let business = RoleRecord {
            scope: RoleScope::Deployment,
            product_id: Some("suite".into()),
            menu_ids: Vec::new(),
            ..RoleRecord::default()
        };
        assert!(
            maintenance_menus_for_empty_deployment_role(&business, Some(&all_mode), &menus)
                .is_none()
        );
    }
}
