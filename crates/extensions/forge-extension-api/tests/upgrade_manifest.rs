//! Extension manifest schema upgrade / rejection fixtures (Plan 06 Task 6).

use forge_extension_api::{
    ExtensionManifest, ManifestError, EXTENSION_MANIFEST_SCHEMA_VERSION,
};

#[test]
fn current_manifest_schema_round_trips() {
    let manifest = ExtensionManifest::compiled("forge.extension.upgrade", "0.1.0");
    assert_eq!(manifest.schema_version, EXTENSION_MANIFEST_SCHEMA_VERSION);
    let json = serde_json::to_value(&manifest).expect("ser");
    let decoded: ExtensionManifest = serde_json::from_value(json).expect("de");
    assert_eq!(decoded.id.as_str(), "forge.extension.upgrade");
}

#[test]
fn unknown_manifest_schema_is_rejected() {
    let mut json = serde_json::to_value(ExtensionManifest::compiled(
        "forge.extension.upgrade",
        "0.1.0",
    ))
    .unwrap();
    json["schema_version"] = serde_json::json!("forge.extension/v0");
    let err = serde_json::from_value::<ExtensionManifest>(json).expect_err("reject");
    let text = err.to_string();
    assert!(
        text.contains("schema") || text.contains("forge.extension"),
        "unexpected error: {text}"
    );
}

#[test]
fn validate_rejects_wrong_schema_version_after_mutation() {
    let mut manifest = ExtensionManifest::compiled("forge.extension.upgrade", "0.1.0");
    manifest.schema_version = "forge.extension/v0".into();
    match manifest.validate() {
        Err(ManifestError::InvalidSchemaVersion(_)) => {}
        other => panic!("expected InvalidSchemaVersion, got {other:?}"),
    }
}
