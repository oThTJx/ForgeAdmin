//! Embedded admin profile resolution for released binaries.

use forge_compose::{
    dump_profile, load_resolved_with_catalog, select_profile_source, EmbeddedProfile,
    ProfileManifest, ProfileSource, ResolvedProfile,
};
use forge_model::load_ai_profile_value;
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

/// Fail closed on the profile's compile declaration.
///
/// `[compile]` is the SKU authority. A profile that declares `[compile]` must
/// match this binary in both directions:
/// - declares `module-console` while the binary was built without it → reject;
/// - omits `module-console` while the binary compiled it → reject.
///
/// Profiles without a `[compile]` section keep the legacy validation (only a
/// declared console feature is checked).
pub fn validate_compile_features(
    profile_name: &str,
    features: &[String],
    compile_declared: bool,
) -> Result<(), String> {
    let declares_console = features.iter().any(|f| f == "module-console");
    let compiled_console = cfg!(feature = "module-console");
    if declares_console && !compiled_console {
        return Err(format!(
            "profile {profile_name:?} declares module-console in [compile].features but the binary was built without it"
        ));
    }
    if compile_declared && !declares_console && compiled_console {
        return Err(format!(
            "profile {profile_name:?} [compile] omits module-console but the binary was built with it; rebuild with the profile's [compile].features or declare module-console"
        ));
    }
    Ok(())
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
