use forge_admin_server::profile::validate_profile;
use forge_compose::ResolvedProfile;

fn profile_with(features: &[&str]) -> ResolvedProfile {
    ResolvedProfile {
        name: "test".into(),
        kind: forge_compose::HostKind::Admin,
        modules: vec![],
        ai: None,
        assistant: None,
        compile_features: features.iter().map(|s| (*s).to_string()).collect(),
    }
}

#[test]
fn console_declared_but_not_compiled_fails_closed() {
    let result = validate_profile(&profile_with(&["module-console"]));
    if cfg!(feature = "module-console") {
        assert!(result.is_ok());
    } else {
        assert!(result.unwrap_err().contains("module-console"));
    }
}

#[test]
fn empty_compile_features_ok() {
    assert!(validate_profile(&profile_with(&[])).is_ok());
}

#[test]
fn embedded_platform_profile_declares_kernel_features() {
    let raw = forge_admin_server::profile::embedded_profile_toml();
    let manifest = forge_admin_server::profile::parse_profile_manifest(raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(
        features.iter().any(|f| f == "profile-health"),
        "[compile].features must parse from the embedded profile"
    );
}

#[test]
fn platform_profile_declares_console() {
    let raw = forge_admin_server::profile::embedded_profile_toml();
    let manifest = forge_admin_server::profile::parse_profile_manifest(raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(features.iter().any(|f| f == "module-console"));
}

#[cfg(feature = "module-console")]
#[test]
fn platform_profile_valid_with_console_compiled() {
    assert!(forge_admin_server::profile::load_boot_profile(None, None).is_ok());
}

#[cfg(not(feature = "module-console"))]
#[test]
fn platform_profile_rejected_without_console_feature() {
    let err = forge_admin_server::profile::load_boot_profile(None, None).unwrap_err();
    assert!(err.contains("module-console"), "{err}");
}

#[test]
fn commerce_profile_omits_console_and_includes_commerce_features() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../profile.commerce.toml");
    let raw = std::fs::read_to_string(&path).expect("profile.commerce.toml");
    let manifest = forge_admin_server::profile::parse_profile_manifest(&raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(!features.iter().any(|f| f == "module-console"));
    assert!(features.iter().any(|f| f == "module-mall"));
}
