use forge_contracts::PlatformVersion;
use forge_plugin_api::contribution::ContributionDescriptor;
use forge_plugin_api::manifest::PluginManifest;
use forge_plugin_api::preflight::{PluginPreflight, PreflightError};

#[test]
fn normalized_route_params_conflict() {
    let mut check = PluginPreflight::new(PlatformVersion::new(1, 0, 0));
    check
        .register(
            PluginManifest::native("forge.plugin.a", "0.1.0"),
            vec![ContributionDescriptor::route("GET", "/users/{id}")],
        )
        .unwrap();
    check
        .register(
            PluginManifest::native("forge.plugin.b", "0.1.0"),
            vec![ContributionDescriptor::route("GET", "/users/{uid}")],
        )
        .unwrap();
    assert!(matches!(
        check.validate(),
        Err(PreflightError::DuplicateContribution { .. })
    ));
}

#[test]
fn undeclared_capability_is_rejected() {
    let mut manifest = PluginManifest::native("forge.plugin.a", "0.1.0");
    manifest.capabilities = vec!["health".into()];
    let mut check = PluginPreflight::new(PlatformVersion::new(1, 0, 0));
    assert!(matches!(
        check.register(
            manifest,
            vec![ContributionDescriptor::resource("orders")]
        ),
        Err(PreflightError::UndeclaredCapability { .. })
    ));
}
