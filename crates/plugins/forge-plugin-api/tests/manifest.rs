use forge_contracts::PlatformVersion;
use forge_plugin_api::manifest::{
    ApiVersionRange, ManifestError, PluginId, PluginManifest,
};

#[test]
fn plugin_ids_are_reverse_dns_and_stable() {
    assert!(PluginId::new("forge.plugin.orders").is_ok());
    assert!(matches!(
        PluginId::new("Orders"),
        Err(ManifestError::InvalidPluginId(_))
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
    let manifest = PluginManifest::native("forge.plugin.orders", "0.1.0");
    let json = serde_json::to_value(&manifest).expect("serialize");
    assert_eq!(json["schema_version"], "forge.plugin/v1");
    let decoded: PluginManifest = serde_json::from_value(json).expect("deserialize");
    assert_eq!(decoded.id.as_str(), "forge.plugin.orders");
}

#[test]
fn manifest_deserialization_rejects_invalid_plugin_id() {
    let mut json = serde_json::to_value(PluginManifest::native(
        "forge.plugin.orders",
        "0.1.0",
    ))
    .unwrap();
    json["id"] = serde_json::json!("Orders");
    assert!(serde_json::from_value::<PluginManifest>(json).is_err());
}
