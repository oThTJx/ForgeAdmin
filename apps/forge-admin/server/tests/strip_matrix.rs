//! Plan 2 Task 9: mall strip surface (resource / route / table / component).

#[cfg(feature = "module-mall")]
mod with_mall {
    use forge_kernel::module::compiled;
    use forge_module_mall::{
        MallModule, ADMIN_ROUTE_PREFIX, COMPONENT_KEY, MODULE_ID, RESOURCE_ID, TABLE_NAME,
    };
    use forge_web::Method;

    #[test]
    fn mall_compiled_and_strip_markers_present() {
        assert!(
            compiled(MODULE_ID).is_some(),
            "mall module must be linked when module-mall is on"
        );
        let m = MallModule::strip_markers();
        assert_eq!(m.resource_id, RESOURCE_ID);
        assert_eq!(m.table, TABLE_NAME);
        assert_eq!(m.route_prefix, ADMIN_ROUTE_PREFIX);
        assert_eq!(m.component_key, COMPONENT_KEY);
        assert!(
            m.migration_sql.contains("mall_order"),
            "migration must create mall_order"
        );
        for col in ["buyer_id", "total_cents", "accrual_id", "created_at"] {
            assert!(
                m.migration_sql.contains(col),
                "mall_order migration missing column {col}"
            );
        }

        let spec = MallModule::resource_definition();
        assert_eq!(spec.id, "mall.order");
        assert_eq!(
            spec.views.list.component_key.as_deref(),
            Some("biz.mall")
        );

        let menu = MallModule::menu_seeds();
        assert_eq!(menu[0].component_key.as_deref(), Some("biz.mall"));

        let router = MallModule::routes();
        let paths: Vec<_> = router
            .routes()
            .iter()
            .map(|r| r.pattern.to_string())
            .collect();
        assert!(
            paths.iter().any(|p| p.starts_with("/admin/mall")),
            "expected /admin/mall/* routes, got {paths:?}"
        );
        let _ = Method::GET;
    }
}

#[cfg(not(feature = "module-mall"))]
mod without_mall {
    use forge_kernel::module::compiled;

    #[test]
    fn mall_not_compiled_when_feature_off() {
        assert!(
            compiled("forge.module.mall").is_none(),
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
