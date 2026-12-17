use forge_admin_server::catalog;
use forge_admin_server::profile::{
    admin_embedded, embedded_profile_toml, load_boot_profile, parse_profile_manifest,
    validate_profile,
};
use forge_compose::{
    load_resolved_with_catalog, preflight_module_kinds, preflight_seams, BundleSource, HostKind,
    ProfileSource, ResolvedProfile,
};

fn profile_with(features: &[&str], compile_declared: bool) -> ResolvedProfile {
    ResolvedProfile {
        name: "test".into(),
        kind: HostKind::Admin,
        modules: vec![],
        ai: None,
        assistant: None,
        compile_features: features.iter().map(|s| (*s).to_string()).collect(),
        compile_declared,
    }
}

fn shipped_profile_path(file_name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(file_name)
}

fn resolve_shipped_profile(file_name: &str) -> ResolvedProfile {
    let source = ProfileSource::File {
        profile: shipped_profile_path(file_name),
        bundles: BundleSource::Embedded,
    };
    load_resolved_with_catalog(source, admin_embedded(), catalog::describe)
        .unwrap_or_else(|e| panic!("resolve shipped profile {file_name}: {e}"))
}

#[test]
fn compile_declaration_fails_closed_when_console_feature_mismatches_binary() {
    let declares_console = profile_with(&["module-console"], true);
    let omits_console = profile_with(&[], true);
    if cfg!(feature = "module-console") {
        assert!(validate_profile(&declares_console).is_ok());
        let err = validate_profile(&omits_console).unwrap_err();
        assert!(err.contains("module-console"), "{err}");
    } else {
        let err = validate_profile(&declares_console).unwrap_err();
        assert!(err.contains("module-console"), "{err}");
        assert!(validate_profile(&omits_console).is_ok());
    }
}

#[test]
fn profile_without_compile_section_keeps_legacy_validation() {
    assert!(validate_profile(&profile_with(&[], false)).is_ok());
    let result = validate_profile(&profile_with(&["module-console"], false));
    if cfg!(feature = "module-console") {
        assert!(result.is_ok());
    } else {
        let err = result.unwrap_err();
        assert!(err.contains("module-console"), "{err}");
    }
}

#[test]
fn embedded_platform_profile_declares_kernel_features() {
    let raw = embedded_profile_toml();
    let manifest = parse_profile_manifest(raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(
        features.iter().any(|f| f == "profile-health"),
        "[compile].features must parse from the embedded profile"
    );
}

#[test]
fn platform_profile_declares_console() {
    let raw = embedded_profile_toml();
    let manifest = parse_profile_manifest(raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(features.iter().any(|f| f == "module-console"));
}

#[cfg(feature = "module-console")]
#[test]
fn platform_profile_valid_with_console_compiled_and_carries_compile_features() {
    let resolved = load_boot_profile(None, None).expect("embedded admin profile");
    assert!(resolved.compile_declared);
    assert!(
        resolved
            .compile_features
            .iter()
            .any(|f| f == "module-console"),
        "ResolvedProfile must carry the profile's [compile].features"
    );
}

#[cfg(not(feature = "module-console"))]
#[test]
fn platform_profile_rejected_without_console_feature() {
    let err = load_boot_profile(None, None).unwrap_err();
    assert!(err.contains("module-console"), "{err}");
}

#[test]
fn commerce_profile_omits_console_and_includes_commerce_features() {
    let path = shipped_profile_path("profile.commerce.toml");
    let raw = std::fs::read_to_string(&path).expect("profile.commerce.toml");
    let manifest = parse_profile_manifest(&raw).expect("parse");
    let features = manifest.compile.map(|c| c.features).unwrap_or_default();
    assert!(!features.iter().any(|f| f == "module-console"));
    assert!(features.iter().any(|f| f == "module-mall"));
    assert!(
        features.iter().any(|f| f == "member"),
        "commerce SKU compiles forge.module.member (provides payer.auth)"
    );
    assert!(
        manifest
            .modules
            .iter()
            .any(|row| row.module == "forge.module.member" && row.enable),
        "commerce SKU enables forge.module.member locally"
    );
}

#[cfg(all(
    feature = "module-console",
    feature = "crm",
    feature = "member",
    feature = "module-ai",
    feature = "module-payment",
    feature = "module-distribution",
    feature = "module-mall",
    feature = "module-cms"
))]
#[test]
fn platform_profile_resolves_and_preflights_under_its_features() {
    let resolved = resolve_shipped_profile("profile.toml");
    validate_profile(&resolved).expect("platform compile declaration matches binary");
    preflight_seams(&resolved, catalog::describe).expect("platform seams");
    preflight_module_kinds(&resolved, catalog::describe).expect("platform module kinds");
    assert!(resolved.compile_declared);
    assert!(resolved
        .compile_features
        .iter()
        .any(|f| f == "module-console"));
}

#[cfg(all(
    not(feature = "module-console"),
    feature = "member",
    feature = "module-payment",
    feature = "module-distribution",
    feature = "module-mall",
    feature = "module-cms"
))]
#[test]
fn commerce_profile_resolves_preflights_and_carries_compile_features() {
    let resolved = resolve_shipped_profile("profile.commerce.toml");
    validate_profile(&resolved).expect("commerce compile declaration matches binary");
    preflight_seams(&resolved, catalog::describe)
        .expect("commerce seams (payer.auth is provided by member)");
    preflight_module_kinds(&resolved, catalog::describe).expect("commerce module kinds");
    assert!(resolved.compile_declared);
    assert!(resolved.compile_features.iter().any(|f| f == "module-mall"));
    assert!(resolved.compile_features.iter().any(|f| f == "module-cms"));
    assert!(resolved.compile_features.iter().any(|f| f == "member"));
    assert!(!resolved
        .compile_features
        .iter()
        .any(|f| f == "module-console"));
    assert!(resolved
        .modules
        .iter()
        .any(|row| row.module == "forge.module.member" && row.enable));
}

#[cfg(feature = "module-console")]
#[test]
fn commerce_profile_rejected_in_console_binary() {
    let err = load_boot_profile(Some(shipped_profile_path("profile.commerce.toml")), None)
        .expect_err("a [compile] profile omitting console must fail closed in a console binary");
    assert!(err.contains("module-console"), "{err}");
}
