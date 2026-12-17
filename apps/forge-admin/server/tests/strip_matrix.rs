//! Plan 2 Task 9: mall strip surface (resource / route / table / component).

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
    #[test]
    fn console_compiled_in_platform_sku() {
        assert!(
            forge_admin_server::module_registry::entry("forge.module.console").is_some(),
            "console must be linked when module-console is on"
        );
    }
}

#[cfg(not(feature = "module-console"))]
mod without_console {
    #[test]
    fn console_absent_in_product_sku() {
        assert!(
            forge_admin_server::module_registry::entry("forge.module.console").is_none(),
            "console must not be linked without module-console"
        );
    }
}
