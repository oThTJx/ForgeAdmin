use std::sync::Arc;

use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_model::SnapshotStore;
use forge_module_ai::{
    build, catalog_descriptor, contributed_menu_seeds, contributed_permission_codes,
    credential_is_admin_resource, resource_definitions, AiBootstrapSeed, AiModule,
    AiModuleBuildInput, NoopAiGateway, SharedAiGateway, MENU_COMPONENT_KEYS, MODULE_ID,
};
use forge_secret::MemorySecretStore;

fn build_input() -> AiModuleBuildInput {
    AiModuleBuildInput {
        secret_store: Arc::new(MemorySecretStore::default()),
        gateway: Arc::new(NoopAiGateway) as SharedAiGateway,
        audit: Arc::new(MemoryAuditLog::new()) as SharedAudit,
        snapshot: SnapshotStore::empty(),
        bootstrap: None,
        plane: None,
        #[cfg(feature = "postgres")]
        store: None,
        credential_pool: None,
        tenant_scoped: false,
    }
}

#[test]
fn descriptor_id_and_seams() {
    let d = catalog_descriptor();
    assert_eq!(d.id.as_str(), MODULE_ID);
    assert!(d.provides.iter().any(|s| s == "ai.model_gateway"));
    assert!(d.requires.iter().any(|s| s == "platform.secrets"));
    let module = AiModule::catalog_descriptor();
    assert_eq!(module.id.as_str(), MODULE_ID);
}

#[test]
fn menus_owned_by_ai_module_with_exact_component_keys() {
    let menus = contributed_menu_seeds();
    assert!(menus.iter().all(|m| m.owner_id == MODULE_ID));
    let keys: Vec<_> = menus
        .iter()
        .filter_map(|m| m.component_key.as_deref())
        .collect();
    for expected in MENU_COMPONENT_KEYS {
        assert!(
            keys.contains(expected),
            "missing component_key {expected}; have {keys:?}"
        );
    }
    assert_eq!(keys.len(), MENU_COMPONENT_KEYS.len());
}

#[test]
fn permission_codes_cover_spec_matrix() {
    let codes = contributed_permission_codes();
    for required in [
        "ai.connection.read",
        "ai.connection.write",
        "ai.model.read",
        "ai.model.write",
        "ai.model.test",
        "ai.route.read",
        "ai.route.write",
        "ai.rate_limit.read",
        "ai.rate_limit.write",
        "ai.budget.read",
        "ai.budget.write",
        "ai.prompt.read",
        "ai.prompt.write",
        "ai.prompt.publish",
        "ai.invocation.read",
        "ai.usage.read",
        "ai.test",
    ] {
        assert!(codes.contains(&required), "missing {required}");
    }
}

#[test]
fn migration_owner_is_module_id() {
    let module = build(build_input()).expect("build");
    let contrib = module.contribute().expect("contribute");
    assert!(contrib.migrations.owners.iter().any(|o| o == MODULE_ID));
    assert!(!contrib.migrations.fragments.is_empty());
}

#[test]
fn admin_resources_match_spec_and_exclude_credentials() {
    let resources = resource_definitions();
    assert!(!credential_is_admin_resource(&resources));
    assert!(!resources.iter().any(|r| r.id.contains("credential")));

    let by_id = |id: &str| {
        resources
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("missing resource {id}"))
    };

    let connection = by_id("ai_connection");
    assert!(connection.actions.iter().any(|a| a.name == "test"));
    // Data scope is role attrs (`data_scope`), not resource scope metadata.
    assert!(connection.scopes.is_empty());

    let model = by_id("ai_model");
    for name in ["test", "discover", "conformance"] {
        assert!(
            model.actions.iter().any(|a| a.name == name),
            "missing {name}"
        );
    }

    let route = by_id("ai_route");
    assert!(route.actions.iter().any(|a| a.name == "resolve"));

    by_id("ai_rate_limit_policy");
    by_id("ai_budget_policy");

    let prompt = by_id("ai_prompt");
    for name in ["publish", "archive", "preview"] {
        assert!(
            prompt.actions.iter().any(|a| a.name == name),
            "missing {name}"
        );
    }

    let invocation = by_id("ai_invocation");
    assert!(invocation.actions.iter().any(|a| a.name == "read"));
    assert!(invocation.actions.iter().any(|a| a.name == "list"));
    assert!(!invocation.actions.iter().any(|a| a.name == "create"));

    let usage = by_id("ai_usage");
    assert!(usage.actions.iter().any(|a| a.name == "list"));
    assert!(!usage.actions.iter().any(|a| a.name == "delete"));
}

#[test]
fn contribute_exposes_resources_menus_permissions_and_routes() {
    let module = build(build_input()).expect("build");
    let contrib = module.contribute().expect("contribute");
    assert!(!contrib.menus.seeds.is_empty());
    assert!(!contrib.permissions.codes.is_empty());
    assert!(!contrib.resources.resources.is_empty());
    assert!(!contrib.protected_routes.catalog.routes().is_empty());
}

#[test]
fn bootstrap_seed_loads_without_secrets() {
    let mut input = build_input();
    input.bootstrap = Some(AiBootstrapSeed::default_seed());
    let module = build(input).expect("build with seed");
    let contrib = module.contribute().expect("contribute");
    assert!(!contrib.protected_routes.catalog.routes().is_empty());
}
