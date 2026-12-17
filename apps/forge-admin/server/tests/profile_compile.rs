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
    // module-console feature 在 Task 2 才创建；本任务阶段必然被拒绝
    //（避免在 feature 未声明时写 cfg(feature = "module-console")）。
    let err = validate_profile(&profile_with(&["module-console"])).unwrap_err();
    assert!(err.contains("module-console"), "{err}");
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
