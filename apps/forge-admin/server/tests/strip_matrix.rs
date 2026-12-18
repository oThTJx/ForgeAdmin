//! Plan 2 Task 9: mall strip surface (resource / route / table / component).

fn admin_route_prefixes() -> Vec<String> {
    use forge_assembly::ContributedModule;
    forge_module_system::SystemModule
        .contribute()
        .expect("system contributions")
        .admin_route_scopes
        .scopes
        .into_iter()
        .flat_map(|scope| scope.prefixes)
        .collect()
}

#[cfg(feature = "module-mall")]
mod with_mall {
    use forge_module_mall::{
        contributed_permission_codes, migration_fragments, MallModule, COMPONENT_KEY, MODULE_ID,
        RESOURCE_ID, TABLE_NAME,
    };

    #[test]
    fn mall_compiled_and_strip_markers_present() {
        assert!(
            forge_admin_server::module_registry::entry(MODULE_ID).is_some(),
            "mall module must be linked when module-mall is on"
        );
        let fragments = migration_fragments();
        let sql = &fragments[0].up_sql;
        assert!(
            sql.contains(TABLE_NAME),
            "migration must create {TABLE_NAME}"
        );
        for col in [
            "checkout_no",
            "merchant_id",
            "buyer_id",
            "payable_cents",
            "created_at_unix_ms",
        ] {
            assert!(
                sql.contains(col),
                "{TABLE_NAME} migration missing column {col}"
            );
        }

        let spec = MallModule::resource_definition();
        assert_eq!(spec.id, RESOURCE_ID);
        assert_eq!(
            spec.views.list.component_key.as_deref(),
            Some(COMPONENT_KEY)
        );
        assert!(contributed_permission_codes().contains(&"mall.access".to_string()));
    }
}

#[cfg(feature = "module-cms")]
mod with_cms {
    use forge_module_cms::{
        catalog_descriptor, contributed_permission_codes, migration_fragments, CmsModule,
        COMPONENT_KEY, MODULE_ID, RESOURCE_ID,
    };

    #[test]
    fn cms_compiled_and_contributions_present() {
        assert!(
            forge_admin_server::module_registry::entry(MODULE_ID).is_some(),
            "cms module must be linked when module-cms is on"
        );
        assert_eq!(catalog_descriptor().id.as_str(), MODULE_ID);
        let sql = &migration_fragments()[0].up_sql;
        assert!(sql.contains("cms_content"));
        let spec = CmsModule::resource_definition();
        assert_eq!(spec.id, RESOURCE_ID);
        assert_eq!(
            spec.views.list.component_key.as_deref(),
            Some(COMPONENT_KEY)
        );
        assert!(contributed_permission_codes().contains(&"cms.manage".to_string()));
    }
}

#[cfg(not(feature = "module-mall"))]
mod without_mall {
    #[test]
    fn mall_not_compiled_when_feature_off() {
        assert!(
            forge_admin_server::module_registry::entry("forge.module.mall").is_none(),
            "mall must not be linked in base strip"
        );
    }

    #[test]
    fn schema_collector_omits_mall_resource() {
        let resources = forge_admin_server::collect_host_admin_resources();
        assert!(
            resources.iter().all(|r| r.id != "mall.order"),
            "base schema must not include mall.order"
        );
    }
}

#[cfg(not(feature = "module-cms"))]
mod without_cms {
    #[test]
    fn schema_collector_omits_cms_resource() {
        let resources = forge_admin_server::collect_host_admin_resources();
        assert!(
            resources.iter().all(|r| r.id != "cms.content"),
            "base schema must not include cms.content"
        );
    }
}

#[cfg(feature = "module-console")]
mod with_console {
    use super::admin_route_prefixes;

    #[test]
    fn control_shell_available_with_console() {
        assert!(
            forge_module_system::control_shell_available(),
            "platform SKU must expose the control shell"
        );
    }

    #[test]
    fn tenant_and_product_admin_routes_present_with_console() {
        let catalog = forge_module_system::routes::protected_route_catalog();
        let keys = catalog.routes();
        for key in [
            "GET /admin/tenants",
            "POST /admin/tenants",
            "PUT /admin/tenants/{id}",
            "DELETE /admin/tenants/{id}",
            "GET /admin/product-catalog",
            "POST /admin/product-catalog",
            "GET /admin/product-catalog/options",
            "PUT /admin/product-catalog/{id}",
            "DELETE /admin/product-catalog/{id}",
            "GET /admin/products/mine",
        ] {
            assert!(
                keys.contains_key(key),
                "{key} must exist with module-console"
            );
        }
        // `/admin/system.tenants` CRUD is mounted from the resource spec; both
        // the spec and its route-scope prefix are console-gated together.
        assert!(forge_admin_server::collect_host_admin_resources()
            .iter()
            .any(|r| r.id == "system.tenants"));
    }

    #[test]
    fn platform_console_menu_management_present_with_console() {
        let catalog = forge_module_system::routes::protected_route_catalog();
        let keys = catalog.routes();
        for key in [
            "GET /admin/menus",
            "POST /admin/menus",
            "PUT /admin/menus/{id}",
            "DELETE /admin/menus/{id}",
            "PUT /admin/menus/reorder",
            "GET /admin/menus/tree",
        ] {
            assert!(
                keys.contains_key(key),
                "{key} must exist with module-console"
            );
        }
        let seeds = forge_module_system::system_menu_seeds();
        for id in [
            "system.tenants",
            "system.products",
            "system.apps",
            "system.menus",
            "button:system.tenant.create",
            "button:system.tenant.update",
            "button:system.tenant.delete",
            "button:system.menu.update",
            "button:system.menu.delete",
            "button:system.product.update",
        ] {
            assert!(
                seeds.iter().any(|seed| seed.id == id),
                "{id} must exist with module-console"
            );
        }
        let codes = forge_module_system::system_permission_codes();
        for code in [
            "system.tenant.access",
            "system.tenant.create",
            "system.tenant.update",
            "system.tenant.delete",
            "system.menu.access",
            "system.menu.update",
            "system.menu.delete",
            "system.product.access",
            "system.product.update",
        ] {
            assert!(
                codes.contains(&code),
                "{code} must be published with module-console"
            );
        }
        // `/admin/system.menus` CRUD is mounted from the resource spec; both
        // the spec and its route-scope prefix are console-gated together.
        let resources = forge_admin_server::collect_host_admin_resources();
        let menus = resources
            .iter()
            .find(|r| r.id == "system.menus")
            .expect("system.menus resource spec must exist with module-console");
        assert_eq!(menus.admin_route_prefix(), "/admin/system.menus");
        assert!(
            admin_route_prefixes().contains(&"/admin/system.menus".to_string()),
            "the /admin/system.menus CRUD mount prefix must be declared with module-console"
        );
    }
}

#[cfg(not(feature = "module-console"))]
mod without_console {
    use super::admin_route_prefixes;

    #[test]
    fn control_shell_unavailable_without_console() {
        assert!(
            !forge_module_system::control_shell_available(),
            "strip SKU must omit the control shell"
        );
    }

    #[test]
    fn tenant_and_product_admin_routes_absent_without_console() {
        // RouteCatalog 不是匹配器；routes() 的 key 形如 "GET /admin/tenants"。
        let catalog = forge_module_system::routes::protected_route_catalog();
        let keys = catalog.routes();
        for key in [
            "GET /admin/tenants",
            "POST /admin/tenants",
            "PUT /admin/tenants/{id}",
            "DELETE /admin/tenants/{id}",
            "GET /admin/product-catalog",
            "POST /admin/product-catalog",
            "GET /admin/product-catalog/options",
            "PUT /admin/product-catalog/{id}",
            "DELETE /admin/product-catalog/{id}",
        ] {
            assert!(
                !keys.contains_key(key),
                "{key} must not exist without module-console"
            );
        }
        for key in [
            "GET /admin/products/mine",
            "POST /admin/session/product",
            "GET /admin/menus/tree",
        ] {
            assert!(
                keys.contains_key(key),
                "{key} stays in the kernel without module-console"
            );
        }
        // The mounted `/admin/system.tenants` CRUD comes from this resource
        // spec; it must vanish together with its route-scope prefix.
        assert!(forge_admin_server::collect_host_admin_resources()
            .iter()
            .all(|r| r.id != "system.tenants"));
    }

    #[test]
    fn platform_console_menu_management_absent_without_console() {
        let catalog = forge_module_system::routes::protected_route_catalog();
        let keys = catalog.routes();
        for key in [
            "GET /admin/menus",
            "POST /admin/menus",
            "PUT /admin/menus/{id}",
            "DELETE /admin/menus/{id}",
            "PUT /admin/menus/reorder",
        ] {
            assert!(
                !keys.contains_key(key),
                "{key} must not exist without module-console"
            );
        }
        // The runtime menu tree stays in the kernel.
        assert!(
            keys.contains_key("GET /admin/menus/tree"),
            "GET /admin/menus/tree stays in the kernel without module-console"
        );

        let seeds = forge_module_system::system_menu_seeds();
        for id in [
            "system.tenants",
            "system.products",
            "system.apps",
            "system.menus",
            "button:system.tenant.create",
            "button:system.tenant.update",
            "button:system.tenant.delete",
            "button:system.menu.update",
            "button:system.menu.delete",
            "button:system.product.update",
        ] {
            assert!(
                seeds.iter().all(|seed| seed.id != id),
                "{id} must be absent without module-console"
            );
        }
        for id in [
            "system.users",
            "system.roles",
            "system.depts",
            "system.dicts",
        ] {
            assert!(
                seeds.iter().any(|seed| seed.id == id),
                "{id} stays in the kernel without module-console"
            );
        }

        let codes = forge_module_system::system_permission_codes();
        for code in [
            "system.tenant.access",
            "system.tenant.create",
            "system.tenant.update",
            "system.tenant.delete",
            "system.menu.access",
            "system.menu.update",
            "system.menu.delete",
            "system.product.access",
            "system.product.update",
        ] {
            assert!(
                !codes.contains(&code),
                "{code} must not be published without module-console"
            );
        }
        for code in [
            "system.user.access",
            "system.role.access",
            "system.dept.access",
            "system.dict.access",
        ] {
            assert!(
                codes.contains(&code),
                "{code} stays in the kernel without module-console"
            );
        }
        // The mounted `/admin/system.menus` CRUD comes from this resource
        // spec; it must vanish together with its route-scope prefix.
        assert!(forge_admin_server::collect_host_admin_resources()
            .iter()
            .all(|r| r.id != "system.menus"));
        assert!(
            forge_module_system::ADMIN_ROUTE_PREFIXES
                .iter()
                .all(|prefix| *prefix != "/admin/system.menus"),
            "console AdminResource mount prefix must not be in kernel ADMIN_ROUTE_PREFIXES"
        );
        let declared_prefixes = admin_route_prefixes();
        for prefix in [
            "/admin/tenants",
            "/admin/product-catalog",
            "/admin/system.tenants",
            "/admin/system.menus",
        ] {
            assert!(
                !declared_prefixes.iter().any(|p| p == prefix),
                "{prefix} must not be a declared route-scope prefix without module-console"
            );
        }
    }
}
