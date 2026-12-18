use forge_admin_runtime::{i18n_map, ApplicationSurface, MenuSeed, ShellIncludes};
use forge_admin_server::catalog::{self, app_catalog_view};
use forge_compose::{resolve_embedded, EmbeddedProfile};
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use forge_module_system::app_catalog::AppCatalog;
use std::collections::BTreeSet;

#[test]
fn describe_uses_generated_registry() {
    let desc = catalog::describe("forge.module.system").expect("system compiled");
    assert_eq!(desc.id.as_str(), "forge.module.system");
    assert!(catalog::describe("forge.module.nope").is_none());
}

#[test]
fn require_feature_fails_closed_for_uncompiled_module() {
    let resolved = resolve_embedded(EmbeddedProfile {
        profile_toml: r#"
name = "t"
kind = "admin"
bundles = []
[[modules]]
id = "ghost"
module = "forge.module.ghost"
enable = true
"#,
        bundles: &[],
    })
    .expect("resolve");
    let err = catalog::require_feature(&resolved).expect_err("ghost must fail");
    assert!(
        err.contains("module not compiled: forge.module.ghost"),
        "got: {err}"
    );
}

#[test]
fn require_feature_accepts_compiled_core_modules() {
    let resolved = resolve_embedded(EmbeddedProfile {
        profile_toml: r#"
name = "t"
kind = "admin"
bundles = []
[[modules]]
id = "system"
module = "forge.module.system"
enable = true
[[modules]]
id = "task"
module = "forge.module.task"
enable = true
"#,
        bundles: &[],
    })
    .expect("resolve");
    catalog::require_feature(&resolved).expect("core modules compiled");
}

fn descriptors() -> Vec<ModuleDescriptor> {
    vec![
        ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
        ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
        ModuleDescriptor::new("forge.module.distribution")
            .module_kind(ModuleKind::Hosted)
            .hosted_by(["forge.module.mall"]),
        // Compiled plugin whose host is neither enabled nor compiled.
        ModuleDescriptor::new("forge.module.orphan")
            .module_kind(ModuleKind::Hosted)
            .hosted_by(["forge.module.crm"]),
        // Unannotated modules default to Internal and never appear.
        ModuleDescriptor::new("forge.module.case-analysis"),
    ]
}

fn surface(title: &str, home: &str, sort: i32) -> ApplicationSurface {
    ApplicationSurface {
        title: title.into(),
        title_i18n: i18n_map(title, title),
        icon: None,
        sort,
        home_path: home.into(),
        includes: ShellIncludes::default(),
    }
}

fn surfaces() -> Vec<(String, ApplicationSurface)> {
    vec![
        (
            "forge.module.system".into(),
            ApplicationSurface {
                title: "平台管理".into(),
                ..surface("平台管理", "/dashboard", 900)
            },
        ),
        (
            "forge.module.mall".into(),
            ApplicationSurface {
                title: "商城".into(),
                ..surface("商城", "/biz/mall", 10)
            },
        ),
    ]
}

fn seeds() -> Vec<MenuSeed> {
    vec![MenuSeed {
        id: "biz.distribution".into(),
        parent_id: None,
        title: "分销".into(),
        title_i18n: i18n_map("分销", "Distribution"),
        menu_type: "menu".into(),
        path: Some("/biz/distribution".into()),
        sort: 45,
        owner_id: "forge.module.distribution".into(),
        ..MenuSeed::default()
    }]
}

fn view() -> catalog::AppCatalogView {
    let descriptors = descriptors();
    let seeds = seeds();
    let apps = AppCatalog::build(&descriptors, &surfaces()).expect("app catalog");
    let enabled: BTreeSet<String> = ["forge.module.system", "forge.module.mall"]
        .into_iter()
        .map(str::to_string)
        .collect();
    app_catalog_view(&apps, &descriptors, &enabled, &seeds)
}

#[test]
fn catalog_lists_apps_with_home_paths_and_compiled_enabled_facts() {
    let view = view();
    let keys: Vec<&str> = view.apps.iter().map(|app| app.app_key.as_str()).collect();
    assert_eq!(keys, vec!["forge.app.mall", "forge.app.platform"]);
    let mall = &view.apps[0];
    assert_eq!(mall.title, "商城");
    assert_eq!(mall.home_path, "/biz/mall");
    assert!(mall.enabled && mall.compiled);
    assert!(!mall.platform);
    assert!(view.apps[1].platform);
}

#[test]
fn catalog_lists_hosted_with_resolved_hosts_and_no_internal_rows() {
    let view = view();
    let ids: Vec<&str> = view.hosted.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["forge.module.distribution", "forge.module.orphan"]
    );

    let distribution = &view.hosted[0];
    assert_eq!(distribution.title, "分销");
    assert!(!distribution.enabled, "profile does not enable it here");
    assert!(distribution.compiled, "registry entry present");
    assert_eq!(distribution.hosts.len(), 1);
    assert_eq!(distribution.hosts[0].id, "forge.module.mall");
    assert_eq!(distribution.hosts[0].title, "商城");
    assert!(distribution.hosts[0].enabled);
    assert!(distribution.all_hosts_enabled);

    let orphan = &view.hosted[1];
    assert_eq!(orphan.title, "Orphan", "falls back to the module id");
    assert!(!orphan.hosts[0].enabled);
    assert!(
        !orphan.all_hosts_enabled,
        "a hosted module with a disabled host is flagged"
    );

    assert!(
        !ids.iter().any(|id| id.contains("case-analysis")),
        "Internal modules never appear"
    );
}

#[test]
fn catalog_wire_shape_is_one_read_only_envelope() {
    let wire = view().to_wire();
    let data = wire.get("data").expect("data envelope");
    assert_eq!(data["apps"][0]["app_key"], "forge.app.mall");
    assert_eq!(data["apps"][0]["enabled"], true);
    assert_eq!(data["apps"][0]["compiled"], true);
    assert_eq!(data["hosted"][0]["hosts"][0]["id"], "forge.module.mall");
    assert_eq!(data["hosted"][0]["all_hosts_enabled"], true);
    // No toggle surface: the catalog is facts only.
    let text = wire.to_string();
    for forbidden in ["\"toggle\"", "\"install\"", "\"action\""] {
        assert!(
            !text.contains(forbidden),
            "wire must not expose {forbidden}"
        );
    }
}
