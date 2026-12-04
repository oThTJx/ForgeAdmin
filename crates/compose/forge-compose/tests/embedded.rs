use forge_compose::{resolve_embedded, EmbeddedProfile, HostKind};

#[test]
fn resolve_embedded_merges_named_bundle() {
    let resolved = resolve_embedded(EmbeddedProfile {
        profile_toml: "name = \"t\"\nkind = \"admin\"\nbundles = [\"base\"]\n",
        bundles: &[(
            "base",
            "name = \"base\"\n[[modules]]\nid = \"system\"\nmodule = \"forge.module.system\"\nenable = true\n",
        )],
    })
    .unwrap();
    assert_eq!(resolved.name, "t");
    assert_eq!(resolved.kind, HostKind::Admin);
    assert_eq!(resolved.modules[0].module, "forge.module.system");
}

#[test]
fn resolve_embedded_rejects_missing_bundle() {
    let err = resolve_embedded(EmbeddedProfile {
        profile_toml: "name = \"t\"\nbundles = [\"missing\"]\n",
        bundles: &[],
    })
    .unwrap_err();
    assert!(
        err.to_string().contains("missing"),
        "error should name the bundle: {err}"
    );
}
