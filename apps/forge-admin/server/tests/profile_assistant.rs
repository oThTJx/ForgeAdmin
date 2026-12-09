//! Profile.assistant.toml + resolved `[ai]` section behavior.

#![cfg(feature = "module-assistant")]

use forge_admin_server::catalog;
use forge_admin_server::openapi::document_host_ops;
use forge_admin_server::profile::admin_embedded;
use forge_compose::{
    load_bundle_file, load_resolved_with_catalog, resolve_with_catalog, BundleSource,
    ProfileManifest, ProfileSource,
};
use forge_model::load_ai_profile_value;
use forge_module_assistant::MODULE_ID as ASSISTANT_ID;
use forge_web_axum::{OpenApiBuilder, OpenApiInfo};
use std::path::PathBuf;

fn assistant_profile_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../profile.assistant.toml")
}

#[test]
fn embedded_bundle_lookup_resolves_profile_assistant_toml() {
    let source = ProfileSource::File {
        profile: assistant_profile_path(),
        bundles: BundleSource::Embedded,
    };
    let resolved = load_resolved_with_catalog(source, admin_embedded(), catalog::describe)
        .expect("profile.assistant.toml should resolve via embedded assistant bundle");
    assert!(
        resolved
            .modules
            .iter()
            .any(|row| row.enable && row.module == ASSISTANT_ID),
        "assistant Module must be enabled"
    );
    assert!(resolved.assistant.is_some(), "assistant section retained");
    assert!(resolved.ai.is_some(), "ai section retained");
}

#[test]
fn file_profile_ai_section_overrides_embedded_default() {
    let toml = r#"
name = "admin"
kind = "admin"
bundles = ["base", "admin", "assistant"]

[ai]
enabled = true
bootstrap_seed = "none"

[assistant.operator]
instructions = "ops"
tools = []
"#;
    let profile: ProfileManifest = toml::from_str(toml).unwrap();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../bundles");
    let bundles = ["base", "admin", "assistant"]
        .into_iter()
        .map(|name| load_bundle_file(dir.join(format!("{name}.bundle.toml"))).unwrap())
        .collect::<Vec<_>>();
    let resolved = resolve_with_catalog(&profile, &bundles, catalog::describe).unwrap();
    let section = load_ai_profile_value(resolved.ai.as_ref())
        .unwrap()
        .expect("ai section");
    assert_eq!(section.bootstrap_seed, "none");
    assert!(section.bootstrap_seed_id().is_none());
}

#[test]
fn load_ai_profile_value_rejects_legacy_keys() {
    let raw: toml::Value = toml::from_str(
        r#"
enabled = true
bootstrap_seed = "default"
gateway_url = "http://legacy"
"#,
    )
    .unwrap();
    let err = load_ai_profile_value(Some(&raw)).expect_err("legacy key");
    assert!(err.to_string().contains("gateway_url"));
}

#[test]
fn openapi_assistant_operations_present_when_feature_compiled() {
    let docs = document_host_ops(
        OpenApiBuilder::new(OpenApiInfo::new("forge-admin", "0.1.0")),
        true,
    );
    let routes = docs.documented_routes();
    let keys = routes.routes();
    assert!(
        keys.contains_key("POST /admin/assistant/conversations/{conversation_id}/turns"),
        "operator turn OpenAPI missing: {:?}",
        keys.keys().collect::<Vec<_>>()
    );
    assert!(
        keys.contains_key("GET /admin/kb/status"),
        "kb status OpenAPI missing"
    );
    assert!(
        keys.contains_key("POST /assistant/conversations/{conversation_id}/turns"),
        "customer turn OpenAPI missing"
    );
}
