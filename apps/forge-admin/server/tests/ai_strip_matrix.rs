//! AI Module strip evidence: feature-on surfaces vs feature-off absence.

#[cfg(feature = "module-ai")]
mod with_ai {
    use forge_module_ai::{
        legacy_admin_paths, owned_admin_paths, schema_mentions_legacy_policy, SCHEMA_SQL, MODULE_ID,
    };

    #[test]
    fn ai_module_linked_when_feature_on() {
        assert!(
            forge_admin_server::module_registry::entry(MODULE_ID).is_some(),
            "forge.module.ai must be in the host registry when module-ai is enabled"
        );
    }

    #[test]
    fn schema_owns_invocation_attempt_and_budget_tables() {
        for table in [
            "forge_ai_provider_connection",
            "forge_ai_provider_credential",
            "forge_ai_model_deployment",
            "forge_ai_route",
            "forge_ai_prompt",
            "forge_ai_prompt_version",
            "forge_ai_budget_policy",
            "forge_ai_invocation",
            "forge_ai_attempt",
            "forge_ai_media_job",
            "forge_ai_usage_daily",
        ] {
            assert!(
                SCHEMA_SQL.contains(table),
                "SCHEMA_SQL missing table {table}"
            );
        }
        assert!(
            !schema_mentions_legacy_policy(),
            "legacy forge_ai_policy must stay stripped"
        );
    }

    #[test]
    fn admin_routes_present_and_legacy_paths_absent() {
        let owned = owned_admin_paths();
        assert!(owned.iter().any(|p| p.contains("/admin/ai/routes")));
        assert!(owned.iter().any(|p| p.contains("/admin/ai/invocations")));
        assert!(owned.iter().any(|p| p.contains("/admin/ai/overview")));
        for path in legacy_admin_paths() {
            assert!(
                !owned.contains(path),
                "owned paths must not include legacy {path}"
            );
            assert!(
                !SCHEMA_SQL.contains(path),
                "schema must not embed legacy path {path}"
            );
        }
    }
}

#[cfg(not(feature = "module-ai"))]
mod without_ai {
    #[test]
    fn ai_module_not_in_registry_when_feature_off() {
        assert!(
            forge_admin_server::module_registry::entry("forge.module.ai").is_none(),
            "feature-off host must not register forge.module.ai"
        );
    }
}
