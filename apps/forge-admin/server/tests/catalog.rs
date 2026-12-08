use forge_admin_server::catalog;
use forge_compose::{resolve_embedded, EmbeddedProfile};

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
