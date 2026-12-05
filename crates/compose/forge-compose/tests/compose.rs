use forge_compose::{
    apply_patches, dump_profile, preflight_seams, resolve_profile, HostKind, ModuleRow,
    ProfileManifest, ResolvedProfile,
};
use forge_kernel::module::ModuleDescriptor;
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
        .any(|m| m.module == "forge.module.orders"));
    assert!(dump_profile(&resolved).contains("forge.module.system"));
}

#[test]
fn preflight_rejects_unknown_module() {
    let resolved = ResolvedProfile {
        name: "x".into(),
        kind: HostKind::Admin,
        modules: vec![row("ghost", "forge.module.missing")],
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
