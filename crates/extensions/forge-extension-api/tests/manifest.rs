use forge_contracts::PlatformVersion;
use forge_extension_api::manifest::{
    ApiVersionRange, ExtensionId, ExtensionManifest, ManifestError,
};

#[test]
fn extension_ids_are_reverse_dns_and_stable() {
    assert!(ExtensionId::new("forge.extension.orders").is_ok());
    assert!(matches!(
        ExtensionId::new("Orders"),
        Err(ManifestError::InvalidExtensionId(_))
    ));
}

#[test]
fn api_range_rejects_incompatible_major_version() {
    let range = ApiVersionRange::major_1();
    assert!(range.accepts(&PlatformVersion::new(1, 9, 0)));
    assert!(!range.accepts(&PlatformVersion::new(2, 0, 0)));
}

#[test]
fn manifest_json_round_trips_with_explicit_schema_version() {
    let manifest = ExtensionManifest::compiled("forge.extension.orders", "0.1.0");
    let json = serde_json::to_value(&manifest).expect("serialize");
    assert_eq!(json["schema_version"], "forge.extension/v1");
    let decoded: ExtensionManifest = serde_json::from_value(json).expect("deserialize");
    assert_eq!(decoded.id.as_str(), "forge.extension.orders");
}

#[test]
fn manifest_deserialization_rejects_invalid_extension_id() {
    let mut json = serde_json::to_value(ExtensionManifest::compiled(
        "forge.extension.orders",
        "0.1.0",
    ))
    .unwrap();
    json["id"] = serde_json::json!("Orders");
    assert!(serde_json::from_value::<ExtensionManifest>(json).is_err());
}
