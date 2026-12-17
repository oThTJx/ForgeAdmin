//! Embedded admin profile resolution for released binaries.

use forge_compose::{
    dump_profile, load_resolved_with_catalog, select_profile_source, EmbeddedProfile,
    ResolvedProfile,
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

/// Fail closed: a profile declaring the platform console must run a binary
/// that compiled it (profile is authoritative; features only trim the binary).
///
/// Until the `module-console` Cargo feature exists the binary never compiles
/// it, so any profile declaring it is rejected unconditionally.
pub fn validate_profile(profile: &ResolvedProfile) -> Result<(), String> {
    if profile
        .compile_features
        .iter()
        .any(|f| f == "module-console")
    {
        return Err(format!(
            "profile {:?} declares module-console but the binary was built without it",
            profile.name
        ));
    }
    Ok(())
}

/// Resolve the boot profile: `--profile` > `FORGE_PROFILE_DIR` > embedded admin.
pub fn load_boot_profile(
    profile_cli: Option<PathBuf>,
    bundles_cli: Option<PathBuf>,
) -> Result<ResolvedProfile, String> {
    let source = select_profile_source(profile_cli, bundles_cli);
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
