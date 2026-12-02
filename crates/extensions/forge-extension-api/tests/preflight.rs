use forge_contracts::PlatformVersion;
use forge_extension_api::contribution::ContributionDescriptor;
use forge_extension_api::manifest::ExtensionManifest;
use forge_extension_api::preflight::{ExtensionPreflight, PreflightError};

#[test]
fn normalized_route_params_conflict() {
    let mut check = ExtensionPreflight::new(PlatformVersion::new(1, 0, 0));
    let mut first = ExtensionManifest::compiled("forge.extension.a", "0.1.0");
    first.contributions = vec![ContributionDescriptor::route("GET", "/users/{id}")];
    check.register(first).unwrap();
    let mut second = ExtensionManifest::compiled("forge.extension.b", "0.1.0");
    second.contributions = vec![ContributionDescriptor::route("GET", "/users/{uid}")];
    check.register(second).unwrap();
    assert!(matches!(
        check.validate(),
        Err(PreflightError::DuplicateContribution { .. })
    ));
}

#[test]
fn undeclared_capability_is_rejected() {
    let mut manifest = ExtensionManifest::compiled("forge.extension.a", "0.1.0");
    manifest.capabilities = vec!["health".into()];
    manifest.contributions = vec![ContributionDescriptor::resource("orders")];
    let mut check = ExtensionPreflight::new(PlatformVersion::new(1, 0, 0));
    assert!(matches!(
        check.register(manifest),
        Err(PreflightError::UndeclaredCapability { .. })
    ));
}
