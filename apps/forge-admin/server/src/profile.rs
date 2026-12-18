//! Embedded admin profile resolution for released binaries.

use forge_compose::{
    dump_profile, load_resolved_with_catalog, select_profile_source, EmbeddedProfile,
    ProfileManifest, ProfileSource, ResolvedProfile,
};
use forge_model::load_ai_profile_value;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Default embedded payload compiled into `forge-admin`.
pub fn admin_embedded() -> EmbeddedProfile {
    EmbeddedProfile {
        profile_toml: crate::embedded::PROFILE_TOML,
        bundles: crate::embedded::BUNDLES,
    }
}

/// Fail closed when `[ai]` is present but invalid.
pub fn validate_ai_section(raw: Option<&toml::Value>) -> Result<(), String> {
    load_ai_profile_value(raw).map_err(|e| format!("[ai] config: {e}"))?;
    Ok(())
}

/// Parse a profile TOML into its manifest (tests / tooling; no runtime validation).
pub fn parse_profile_manifest(raw: &str) -> Result<forge_compose::ProfileManifest, String> {
    toml::from_str(raw).map_err(|e| format!("profile.toml: {e}"))
}

/// Cargo features that are opt-in developer, AI or observability surfaces
/// rather than SKU modules. A binary built with them (for example
/// `cargo test --all-features`) may carry them without any profile declaring
/// them, because no product SKU ships them. Every other compiled feature must
/// be declared by `[compile].features`.
pub const NON_SKU_OPT_IN_FEATURES: &[&str] = &[
    "agent-run",
    "mcp-http",
    "module-assistant",
    "module-case-analysis",
    "otel",
];

/// Fail closed on the profile's compile declaration.
///
/// `[compile]` is the SKU authority (ADR-034): a profile that declares it owns
/// the complete feature set this binary must have been built with. The
/// declaration and the features compiled into this binary (`build.rs`
/// `COMPILED_FEATURES`) are compared in both directions:
/// - the profile declares a feature the binary lacks → reject;
/// - the binary was compiled with a feature the profile does not declare →
///   reject, so a default-feature build cannot silently ship modules (for
///   example `crm` / `module-ai`) that the SKU never declared.
///
/// Features in [`NON_SKU_OPT_IN_FEATURES`] are excluded from the reverse
/// direction: they are developer/AI surfaces no SKU ships (`--all-features`
/// test builds enable them), so their presence is not an undeclared SKU module.
///
/// Profiles without a `[compile]` section make no SKU claim and stay valid:
/// `apps/worker` and `apps/api-minimal` are runtime-trimming profiles run on
/// whatever host binary is available (`--profile` / `--role` prove the base is
/// not Admin-only), so they cannot be forced to mirror one build's feature set.
/// Such a profile cannot declare features either (the list lives in `[compile]`),
/// so there is nothing to compare in either direction.
pub fn validate_compile_features(
    profile_name: &str,
    features: &[String],
    compile_declared: bool,
) -> Result<(), String> {
    if !compile_declared {
        return Ok(());
    }
    let declared: BTreeSet<&str> = features.iter().map(String::as_str).collect();
    let compiled: BTreeSet<&str> = crate::compiled_features().iter().copied().collect();
    let missing: Vec<&str> = declared.difference(&compiled).copied().collect();
    let extra: Vec<&str> = compiled
        .difference(&declared)
        .copied()
        .filter(|feature| !NON_SKU_OPT_IN_FEATURES.contains(feature))
        .collect();
    if missing.is_empty() && extra.is_empty() {
        return Ok(());
    }
    let mut mismatch = Vec::new();
    if !missing.is_empty() {
        mismatch.push(format!(
            "declares but binary lacks [{}]",
            missing.join(", ")
        ));
    }
    if !extra.is_empty() {
        mismatch.push(format!(
            "binary compiled but profile omits [{}]",
            extra.join(", ")
        ));
    }
    Err(format!(
        "profile {profile_name:?} [compile].features mismatch: {}. Rebuild with `cargo build -p forge-admin-server --no-default-features --features \"{}\"` or correct [compile].features so it equals the compiled feature set",
        mismatch.join("; "),
        declared.into_iter().collect::<Vec<_>>().join(" ")
    ))
}

/// Fail closed on a resolved profile's compile declaration.
pub fn validate_profile(profile: &ResolvedProfile) -> Result<(), String> {
    validate_compile_features(
        &profile.name,
        &profile.compile_features,
        profile.compile_declared,
    )
}

/// Read the selected profile manifest (name + `[compile]`) without resolving bundles.
fn selected_profile_manifest(source: &ProfileSource) -> Result<ProfileManifest, String> {
    match source {
        ProfileSource::Embedded => parse_profile_manifest(crate::embedded::PROFILE_TOML),
        ProfileSource::Dir(dir) => {
            let path = dir.join("profile.toml");
            let raw = std::fs::read_to_string(&path)
                .map_err(|e| format!("load profile {}: {e}", path.display()))?;
            parse_profile_manifest(&raw)
        }
        ProfileSource::File { profile, .. } => {
            let raw = std::fs::read_to_string(profile)
                .map_err(|e| format!("load profile {}: {e}", profile.display()))?;
            parse_profile_manifest(&raw)
        }
    }
}

/// Resolve the boot profile: `--profile` > `FORGE_PROFILE_DIR` > embedded admin.
pub fn load_boot_profile(
    profile_cli: Option<PathBuf>,
    bundles_cli: Option<PathBuf>,
) -> Result<ResolvedProfile, String> {
    let source = select_profile_source(profile_cli, bundles_cli);
    // Check the compile declaration before module resolution: when the binary
    // lacks `module-console`, an enabled console row would otherwise fail first
    // with a generic unknown-module error instead of the SKU mismatch.
    let manifest = selected_profile_manifest(&source)?;
    let compile_declared = manifest.compile.is_some();
    let declared = manifest
        .compile
        .as_ref()
        .map(|c| c.features.as_slice())
        .unwrap_or_default();
    validate_compile_features(&manifest.name, declared, compile_declared)?;
    let resolved = load_resolved_with_catalog(source, admin_embedded(), crate::catalog::describe)?;
    validate_ai_section(resolved.ai.as_ref())?;
    validate_profile(&resolved)?;
    Ok(resolved)
}

/// Format for `--check-profile`.
pub fn check_profile_text(
    profile_cli: Option<PathBuf>,
    bundles_cli: Option<PathBuf>,
) -> Result<String, String> {
    let resolved = load_boot_profile(profile_cli, bundles_cli)?;
    Ok(dump_profile(&resolved))
}

/// Embedded default profile TOML (for tests / docs tooling).
pub fn embedded_profile_toml() -> &'static str {
    crate::embedded::PROFILE_TOML
}
