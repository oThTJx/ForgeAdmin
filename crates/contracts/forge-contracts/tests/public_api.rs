use forge_contracts::{CompatibilityLevel, PlatformVersion, PLATFORM_API_VERSION};

#[test]
fn contract_crate_exposes_platform_version_and_compatibility_levels() {
    assert_eq!(PLATFORM_API_VERSION.major, 1);
    assert_eq!(CompatibilityLevel::Stable, CompatibilityLevel::Stable);
    let _ = PlatformVersion::new(1, 0, 0);
}
