//! Task 29D: case-analysis optional Proof tracer — compile strip + menu honesty.

#[cfg(feature = "module-case-analysis")]
mod with_case_analysis {
    use forge_kernel::module::ModuleAppBuilder;
    use forge_module_case_analysis::{
        CaseAnalysisModule, COMPONENT_KEY, MENU_ID, MODULE_ID, RUN_KIND,
    };

    #[test]
    fn case_analysis_compiled_and_contributes_run_entry() {
        assert!(
            forge_admin_server::module_registry::entry(MODULE_ID).is_some(),
            "case-analysis must be linked when module-case-analysis is on"
        );
        let mut app = ModuleAppBuilder::new()
            .module(CaseAnalysisModule)
            .build()
            .expect("compose");
        let kinds = app
            .contributions_mut()
            .take::<forge_run::RunKindContribution>()
            .expect("kinds");
        assert!(kinds.kinds.iter().any(|k| k == RUN_KIND));
        let menus = app
            .contributions_mut()
            .take::<forge_admin_runtime::MenuContribution>()
            .expect("menus");
        let seed = menus.seeds.iter().find(|m| m.id == MENU_ID).expect("menu");
        assert_eq!(seed.component_key.as_deref(), Some(COMPONENT_KEY));
    }
}

#[cfg(not(feature = "module-case-analysis"))]
mod without_case_analysis {
    #[test]
    fn case_analysis_not_compiled_when_feature_off() {
        assert!(
            forge_admin_server::module_registry::entry("forge.module.case_analysis").is_none(),
            "case-analysis must stay off the base binary"
        );
    }

    #[test]
    fn host_schema_omits_case_analysis_resource() {
        let resources = forge_admin_server::collect_host_admin_resources();
        assert!(
            resources
                .iter()
                .all(|r| !r.id.contains("case") && r.owner_id != "forge.module.case_analysis"),
            "base schema must not include case-analysis product resources"
        );
    }
}
