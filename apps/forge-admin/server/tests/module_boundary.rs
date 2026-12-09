//! Module boundary unification: assistant depends on AI via descriptor + Profile.

#![cfg(feature = "module-assistant")]

use forge_admin_server::catalog;
use forge_admin_server::profile::{admin_embedded, embedded_profile_toml};
use forge_compose::{
    load_bundle_file, resolve_from_parts, resolve_with_catalog, BundleManifest, ComposeError,
    ModuleRow, ProfileManifest,
};
use forge_module_ai::MODULE_ID as AI_ID;
use forge_module_assistant::MODULE_ID as ASSISTANT_ID;
use std::path::PathBuf;

fn assistant_profile_toml() -> &'static str {
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../profile.assistant.toml"
    ))
}

fn bundles() -> Vec<BundleManifest> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../bundles");
    ["base", "admin", "assistant", "api-minimal", "worker"]
        .into_iter()
        .map(|name| {
            load_bundle_file(dir.join(format!("{name}.bundle.toml")))
                .unwrap_or_else(|e| panic!("load {name} bundle: {e}"))
        })
        .collect()
}

fn manifest(toml: &str) -> ProfileManifest {
    toml::from_str(toml).expect("profile toml")
}

#[test]
fn registry_contains_assistant_when_feature_on() {
    assert!(
        forge_admin_server::module_registry::entry(ASSISTANT_ID).is_some(),
        "module-assistant feature must register forge.module.assistant"
    );
}

#[test]
fn default_profile_does_not_enable_assistant() {
    let resolved = resolve_from_parts(manifest(embedded_profile_toml()), &bundles())
        .expect("default profile resolves");
    assert!(
        !resolved
            .modules
            .iter()
            .any(|row| row.enable && row.module == ASSISTANT_ID),
        "default Admin Profile must leave forge.module.assistant disabled"
    );
}

#[test]
fn assistant_feature_without_profile_enable_contributes_no_assistant_menu() {
    let resolved = resolve_with_catalog(
        &manifest(embedded_profile_toml()),
        &bundles(),
        catalog::describe,
    )
    .expect("default catalog resolve");
    assert!(resolved
        .modules
        .iter()
        .all(|row| row.module != ASSISTANT_ID || !row.enable));
}

#[test]
fn successful_resolution_orders_ai_before_assistant() {
    let resolved = resolve_with_catalog(
        &manifest(assistant_profile_toml()),
        &bundles(),
        catalog::describe,
    )
    .expect("assistant profile resolves");
    let ids: Vec<_> = resolved
        .modules
        .iter()
        .filter(|r| r.enable)
        .map(|r| r.module.as_str())
        .collect();
    let ai = ids.iter().position(|id| *id == AI_ID).expect("ai present");
    let assistant = ids
        .iter()
        .position(|id| *id == ASSISTANT_ID)
        .expect("assistant present");
    assert!(
        ai < assistant,
        "forge.module.ai must precede forge.module.assistant: {ids:?}"
    );
}

#[test]
fn assistant_with_disabled_ai_returns_disabled_dependency() {
    let mut profile = manifest(assistant_profile_toml());
    profile.modules.push(ModuleRow {
        id: "ai".into(),
        module: AI_ID.into(),
        enable: false,
        config: toml::Value::Table(Default::default()),
    });
    let err = resolve_with_catalog(&profile, &bundles(), catalog::describe)
        .expect_err("disabled AI must fail");
    match err {
        ComposeError::DisabledDependency { module, dependency } => {
            assert_eq!(module, ASSISTANT_ID);
            assert_eq!(dependency, AI_ID);
        }
        other => panic!("expected DisabledDependency, got {other}"),
    }
}

#[test]
fn assistant_with_missing_ai_descriptor_returns_missing_dependency() {
    let err = resolve_with_catalog(
        &manifest(assistant_profile_toml()),
        &bundles(),
        |id| {
            if id == AI_ID {
                None
            } else {
                catalog::describe(id)
            }
        },
    )
    .expect_err("missing AI descriptor must fail");
    match err {
        ComposeError::MissingDependency { module, dependency } => {
            assert_eq!(module, ASSISTANT_ID);
            assert_eq!(dependency, AI_ID);
        }
        ComposeError::UnknownModule(id) => {
            assert_eq!(id, AI_ID);
        }
        other => panic!("expected MissingDependency/UnknownModule for AI, got {other}"),
    }
}

#[test]
fn menu_fixture_uses_module_owner_not_host_owner() {
    let menus = forge_admin_server::wiring::menu_seeds_fixture::active_menu_seed_fixture();
    let assistant = menus
        .iter()
        .find(|m| m.id == "ops.assistant")
        .expect("ops.assistant menu");
    assert_eq!(assistant.owner_id, ASSISTANT_ID);
    assert!(!assistant.owner_id.starts_with("forge.host."));
    if let Some(kb) = menus.iter().find(|m| m.id == "ops.kb") {
        assert_eq!(kb.owner_id, ASSISTANT_ID);
    }
}

#[test]
fn admin_embedded_lists_assistant_bundle() {
    let names: Vec<_> = admin_embedded()
        .bundles
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert!(
        names.contains(&"assistant"),
        "admin_embedded must include assistant bundle: {names:?}"
    );
}
