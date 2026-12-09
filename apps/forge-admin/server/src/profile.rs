//! Embedded admin profile resolution for released binaries.

use forge_compose::{
    dump_profile, load_resolved_with_catalog, select_profile_source, EmbeddedProfile,
    ProfileManifest, ResolvedProfile,
};
use forge_model::load_ai_profile_value;
use std::path::PathBuf;

const ADMIN_PROFILE_TOML: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../profile.toml"));
const BUNDLE_BASE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../bundles/base.bundle.toml"
));
const BUNDLE_ADMIN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../bundles/admin.bundle.toml"
));
const BUNDLE_ASSISTANT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../bundles/assistant.bundle.toml"
));
const BUNDLE_API_MINIMAL: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../bundles/api-minimal.bundle.toml"
));
const BUNDLE_WORKER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../bundles/worker.bundle.toml"
));

/// Default embedded payload compiled into `forge-admin`.
pub fn admin_embedded() -> EmbeddedProfile {
    EmbeddedProfile {
        profile_toml: ADMIN_PROFILE_TOML,
        bundles: &[
            ("base", BUNDLE_BASE),
            ("admin", BUNDLE_ADMIN),
            ("assistant", BUNDLE_ASSISTANT),
            ("api-minimal", BUNDLE_API_MINIMAL),
            ("worker", BUNDLE_WORKER),
        ],
    }
}

/// Fail closed when `[ai]` is present but invalid.
pub fn validate_ai_section(raw: Option<&toml::Value>) -> Result<(), String> {
    load_ai_profile_value(raw).map_err(|e| format!("[ai] config: {e}"))?;
    Ok(())
}

/// Resolve the boot profile: `--profile` > `FORGE_PROFILE_DIR` > embedded admin.
pub fn load_boot_profile(
    profile_cli: Option<PathBuf>,
    bundles_cli: Option<PathBuf>,
) -> Result<ResolvedProfile, String> {
    let source = select_profile_source(profile_cli, bundles_cli);
    let resolved =
        load_resolved_with_catalog(source, admin_embedded(), crate::catalog::describe)?;
    validate_ai_section(resolved.ai.as_ref())?;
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
    ADMIN_PROFILE_TOML
}

/// Parse a ProfileManifest from embedded admin TOML (tests).
pub fn embedded_manifest() -> Result<ProfileManifest, String> {
    toml::from_str(ADMIN_PROFILE_TOML).map_err(|e| format!("parse embedded profile: {e}"))
}
