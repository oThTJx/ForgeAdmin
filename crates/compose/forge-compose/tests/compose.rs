use forge_compose::{
    apply_patches, dump_profile, load_resolved_with_catalog, preflight_module_kinds,
    preflight_seams, resolve_from_parts, resolve_profile, EmbeddedProfile, HostKind, ModuleRow,
    ProfileManifest, ProfileSource, ResolvedProfile,
};
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use std::path::PathBuf;

fn row(id: &str, module: &str) -> ModuleRow {
    ModuleRow {
        id: id.into(),
        module: module.into(),
        enable: true,
        config: toml::Value::Table(Default::default()),
    }
}

#[test]
fn insert_appends_new_id() {
    let base = vec![row("system", "forge.module.system")];
    let patch = vec![row("task", "forge.module.task")];
    let resolved = apply_patches(&base, &patch);
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved[0].id, "system");
    assert_eq!(resolved[1].id, "task");
}

#[test]
fn replace_by_id_keeps_last_write() {
    let base = vec![row("system", "forge.module.system")];
    let patch = vec![ModuleRow {
        id: "system".into(),
        module: "forge.module.system".into(),
        enable: false,
        config: toml::Value::Table(Default::default()),
    }];
    let resolved = apply_patches(&base, &patch);
    assert!(resolved.is_empty());
}

#[test]
fn replace_by_id_overrides_module_string() {
    let base = vec![row("core", "forge.module.system")];
    let patch = vec![row("core", "forge.module.task")];
    let resolved = apply_patches(&base, &patch);
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].module, "forge.module.task");
}

#[test]
fn profile_loads_repo_bundles() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("repo root");
    let profile = ProfileManifest {
        name: "admin".into(),
        kind: HostKind::Admin,
        bundles: vec!["base".into(), "admin".into()],
        modules: vec![],
        ai: None,
        assistant: None,
        compile: None,
    };
    let resolved = resolve_profile(&profile, root.join("bundles")).expect("resolve");
    assert_eq!(resolved.name, "admin");
    assert!(resolved
        .modules
        .iter()
        .any(|m| m.module == "forge.module.system"));
    assert!(resolved
        .modules
        .iter()
        .any(|m| m.module == "forge.module.crm"));
    assert!(dump_profile(&resolved).contains("forge.module.system"));
}

#[test]
fn resolve_from_parts_retains_ai_and_assistant() {
    let profile = ProfileManifest {
        name: "cfg".into(),
        kind: HostKind::Admin,
        bundles: vec![],
        modules: vec![],
        ai: Some(toml::from_str("enabled = true").unwrap()),
        assistant: Some(toml::from_str("[operator]\ninstructions = \"ops\"").unwrap()),
        compile: None,
    };
    let resolved = resolve_from_parts(profile, &[]).expect("resolve");
    assert_eq!(resolved.ai, Some(toml::from_str("enabled = true").unwrap()));
    assert_eq!(
        resolved.assistant,
        Some(toml::from_str("[operator]\ninstructions = \"ops\"").unwrap())
    );
}

#[test]
fn load_resolved_with_catalog_expands_deps_and_rejects_contract_mismatch() {
    let embedded = EmbeddedProfile {
        profile_toml: r#"
name = "mall-only"
kind = "admin"
bundles = []

[[modules]]
id = "mall"
module = "forge.module.mall"
enable = true
"#,
        bundles: &[],
    };
    let describe = |id: &str| match id {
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
    };

    let resolved =
        load_resolved_with_catalog(ProfileSource::Embedded, embedded, describe).expect("expand");
    let ids: Vec<_> = resolved.modules.iter().map(|m| m.module.as_str()).collect();
    assert_eq!(ids, vec!["forge.module.distribution", "forge.module.mall"]);

    let mismatch = EmbeddedProfile {
        profile_toml: r#"
name = "mall-mismatch"
kind = "admin"
bundles = []

[[modules]]
id = "dist"
module = "forge.module.distribution"
enable = true

[[modules]]
id = "mall"
module = "forge.module.mall-strict"
enable = true
"#,
        bundles: &[],
    };
    let err = load_resolved_with_catalog(ProfileSource::Embedded, mismatch, describe)
        .expect_err("contract mismatch");
    assert!(
        err.contains("^0.3") || err.to_lowercase().contains("contract"),
        "{err}"
    );
}

#[test]
fn preflight_rejects_unknown_module() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![row("ghost", "forge.module.missing")],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    let err = preflight_seams(&resolved, |_| None).expect_err("unknown");
    assert!(err.to_string().contains("unknown") || err.to_string().contains("missing"));
}

#[test]
fn preflight_rejects_missing_seam() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Minimal,
        modules: vec![row("task", "forge.module.task")],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    let err = preflight_seams(&resolved, |id| match id {
        "forge.module.task" => {
            Some(ModuleDescriptor::new("forge.module.task").requires("admin.system"))
        }
        _ => None,
    })
    .expect_err("missing seam");
    let msg = err.to_string();
    assert!(
        msg.contains("admin.system") || msg.contains("missing"),
        "{msg}"
    );
}

#[test]
fn preflight_rejects_duplicate_seam_provider() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![row("a", "forge.module.a"), row("b", "forge.module.b")],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    let err = preflight_seams(&resolved, |id| match id {
        "forge.module.a" => Some(ModuleDescriptor::new("forge.module.a").provides("auth")),
        "forge.module.b" => Some(ModuleDescriptor::new("forge.module.b").provides("auth")),
        _ => None,
    })
    .expect_err("duplicate seam");
    assert!(
        err.to_string().contains("auth") || err.to_string().to_lowercase().contains("duplicate")
    );
}

#[test]
fn preflight_ok_when_requires_satisfied() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![
            row("system", "forge.module.system"),
            row("task", "forge.module.task"),
        ],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    preflight_seams(&resolved, |id| match id {
        "forge.module.system" => {
            Some(ModuleDescriptor::new("forge.module.system").provides("admin.system"))
        }
        "forge.module.task" => Some(
            ModuleDescriptor::new("forge.module.task")
                .provides("admin.task")
                .requires("admin.system"),
        ),
        _ => None,
    })
    .expect("ok");
}

#[test]
fn module_kinds_reject_hosted_without_enabled_host() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![row("distribution", "forge.module.distribution")],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    let err = preflight_module_kinds(&resolved, |id| match id {
        "forge.module.distribution" => Some(
            ModuleDescriptor::new("forge.module.distribution")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ),
        _ => None,
    })
    .expect_err("hosted alone");
    let msg = err.to_string();
    assert!(
        msg.contains("HostedHostMissing")
            || msg.contains("no enabled host")
            || msg.contains("distribution"),
        "{msg}"
    );
}

#[test]
fn module_kinds_ok_with_enabled_host() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![
            row("mall", "forge.module.mall"),
            row("distribution", "forge.module.distribution"),
        ],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    preflight_module_kinds(&resolved, |id| match id {
        "forge.module.mall" => {
            Some(ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App))
        }
        "forge.module.distribution" => Some(
            ModuleDescriptor::new("forge.module.distribution")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ),
        _ => None,
    })
    .expect("hosted + host");
}

#[test]
fn module_kinds_reject_hosted_to_hosted() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![
            row("mall", "forge.module.mall"),
            row("mid", "forge.module.mid"),
            row("leaf", "forge.module.leaf"),
        ],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    preflight_module_kinds(&resolved, |id| match id {
        "forge.module.mall" => {
            Some(ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App))
        }
        "forge.module.mid" => Some(
            ModuleDescriptor::new("forge.module.mid")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ),
        "forge.module.leaf" => Some(
            ModuleDescriptor::new("forge.module.leaf")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mid"]),
        ),
        _ => None,
    })
    .expect_err("hosted->hosted is not allowed");
}

#[test]
fn module_kinds_reject_chain_ending_at_disabled_host() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![
            ModuleRow {
                id: "mall".into(),
                module: "forge.module.mall".into(),
                enable: false,
                config: toml::Value::Table(Default::default()),
            },
            row("mid", "forge.module.mid"),
            row("leaf", "forge.module.leaf"),
        ],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    let err = preflight_module_kinds(&resolved, |id| match id {
        "forge.module.mall" => {
            Some(ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App))
        }
        "forge.module.mid" => Some(
            ModuleDescriptor::new("forge.module.mid")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ),
        "forge.module.leaf" => Some(
            ModuleDescriptor::new("forge.module.leaf")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mid"]),
        ),
        _ => None,
    })
    .expect_err("disabled terminus");
    let msg = err.to_string();
    assert!(
        msg.contains("HostedHost") || msg.contains("host") || msg.contains("chain"),
        "{msg}"
    );
}

#[test]
fn module_kinds_reject_cycle() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![row("a", "forge.module.a"), row("b", "forge.module.b")],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    let err = preflight_module_kinds(&resolved, |id| match id {
        "forge.module.a" => Some(
            ModuleDescriptor::new("forge.module.a")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.b"]),
        ),
        "forge.module.b" => Some(
            ModuleDescriptor::new("forge.module.b")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.a"]),
        ),
        _ => None,
    })
    .expect_err("cycle");
    let msg = err.to_string();
    assert!(
        msg.contains("cycle")
            || msg.contains("HostedChainBroken")
            || msg.contains("chain")
            || msg.contains("host"),
        "{msg}"
    );
}

#[test]
fn module_kinds_validate_every_declared_host() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![
            row("hosted", "forge.module.hosted"),
            row("app", "forge.module.app"),
            row("other", "forge.module.other"),
        ],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    // The first host is a valid App; the second is another Hosted module. A
    // preflight that only inspects `hosts.first()` would accept this.
    let err = preflight_module_kinds(&resolved, |id| match id {
        "forge.module.hosted" => Some(
            ModuleDescriptor::new("forge.module.hosted")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.app", "forge.module.other"]),
        ),
        "forge.module.app" => {
            Some(ModuleDescriptor::new("forge.module.app").module_kind(ModuleKind::App))
        }
        "forge.module.other" => {
            Some(ModuleDescriptor::new("forge.module.other").module_kind(ModuleKind::Hosted))
        }
        _ => None,
    })
    .expect_err("second declared host must be validated");
    let msg = err.to_string();
    assert!(
        msg.contains("forge.module.other") && msg.contains("host"),
        "{msg}"
    );
}
