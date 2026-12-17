use forge_compose::{
    resolve_with_catalog, BundleManifest, ComposeError, HostKind, ModuleRow, ProfileManifest,
};
use forge_kernel::module::ModuleDescriptor;

fn row(id: &str, module: &str, enable: bool) -> ModuleRow {
    ModuleRow {
        id: id.into(),
        module: module.into(),
        enable,
        config: toml::Value::Table(Default::default()),
    }
}

fn describe(id: &str) -> Option<ModuleDescriptor> {
    match id {
        "forge.module.distribution" => Some(
            ModuleDescriptor::new("forge.module.distribution")
                .try_version("0.2.0")
                .expect("semver")
                .provides("distribution"),
        ),
        "forge.module.mall" => Some(
            ModuleDescriptor::new("forge.module.mall")
                .try_version("0.2.0")
                .expect("semver")
                .depends_on("forge.module.distribution")
                .depends_on_contract("forge.module.distribution", "^0.2")
                .requires("distribution"),
        ),
        "forge.module.mall-strict" => Some(
            ModuleDescriptor::new("forge.module.mall-strict")
                .try_version("0.2.0")
                .expect("semver")
                .depends_on("forge.module.distribution")
                .depends_on_contract("forge.module.distribution", "^0.3")
                .requires("distribution"),
        ),
        _ => None,
    }
}

#[test]
fn mall_only_profile_auto_adds_distribution_before_mall() {
    let profile = ProfileManifest {
        name: "mall-only".into(),
        kind: HostKind::Admin,
        bundles: vec![],
        modules: vec![row("mall", "forge.module.mall", true)],
        ai: None,
        assistant: None,
        compile: None,
    };
    let resolved = resolve_with_catalog(&profile, &[], describe).expect("resolve");
    let ids: Vec<_> = resolved.modules.iter().map(|m| m.module.as_str()).collect();
    assert_eq!(
        ids,
        vec!["forge.module.distribution", "forge.module.mall"],
        "distribution must be auto-added and ordered before mall"
    );
}

#[test]
fn disabled_provider_errors() {
    let profile = ProfileManifest {
        name: "mall-disabled-dist".into(),
        kind: HostKind::Admin,
        bundles: vec![],
        modules: vec![
            row("dist", "forge.module.distribution", false),
            row("mall", "forge.module.mall", true),
        ],
        ai: None,
        assistant: None,
        compile: None,
    };
    let err = resolve_with_catalog(&profile, &[], describe).expect_err("disabled dep");
    match err {
        ComposeError::DisabledDependency { module, dependency } => {
            assert_eq!(module, "forge.module.mall");
            assert_eq!(dependency, "forge.module.distribution");
        }
        other => panic!("expected DisabledDependency, got {other}"),
    }
}

#[test]
fn contract_mismatch_names_both_versions() {
    let profile = ProfileManifest {
        name: "mall-mismatch".into(),
        kind: HostKind::Admin,
        bundles: vec![],
        modules: vec![
            row("dist", "forge.module.distribution", true),
            row("mall", "forge.module.mall-strict", true),
        ],
        ai: None,
        assistant: None,
        compile: None,
    };
    let err = resolve_with_catalog(&profile, &[], describe).expect_err("mismatch");
    let msg = err.to_string();
    assert!(msg.contains("^0.3"), "{msg}");
    assert!(msg.contains("0.2.0"), "{msg}");
    match err {
        ComposeError::ContractMismatch {
            module,
            dependency,
            required,
            found,
        } => {
            assert_eq!(module, "forge.module.mall-strict");
            assert_eq!(dependency, "forge.module.distribution");
            assert_eq!(required, "^0.3");
            assert_eq!(found, "0.2.0");
        }
        other => panic!("expected ContractMismatch, got {other}"),
    }
}

#[test]
fn missing_dependency_errors_when_unknown() {
    let profile = ProfileManifest {
        name: "orphan".into(),
        kind: HostKind::Admin,
        bundles: vec![],
        modules: vec![row("mall", "forge.module.mall", true)],
        ai: None,
        assistant: None,
        compile: None,
    };
    let err = resolve_with_catalog(&profile, &[], |id| match id {
        // Mall is known but its required provider cannot be described.
        "forge.module.mall" => Some(
            ModuleDescriptor::new("forge.module.mall")
                .try_version("0.2.0")
                .expect("semver")
                .depends_on("forge.module.distribution")
                .requires("distribution"),
        ),
        _ => None,
    })
    .expect_err("missing");
    match err {
        ComposeError::MissingDependency { module, dependency } => {
            assert_eq!(module, "forge.module.mall");
            assert_eq!(dependency, "forge.module.distribution");
        }
        other => panic!("expected MissingDependency, got {other}"),
    }
}

#[test]
fn bundle_then_profile_still_expands() {
    let bundles = [BundleManifest {
        name: "shop".into(),
        modules: vec![row("mall", "forge.module.mall", true)],
    }];
    let profile = ProfileManifest {
        name: "shop".into(),
        kind: HostKind::Admin,
        bundles: vec!["shop".into()],
        modules: vec![],
        ai: None,
        assistant: None,
        compile: None,
    };
    let resolved = resolve_with_catalog(&profile, &bundles, describe).expect("resolve");
    assert_eq!(resolved.modules[0].module, "forge.module.distribution");
    assert_eq!(resolved.modules[1].module, "forge.module.mall");
}
