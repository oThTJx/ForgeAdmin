//! Embedded admin profile resolution for released binaries.

use forge_compose::{
    dump_profile, load_resolved, select_profile_source, EmbeddedProfile, ProfileManifest,
    ResolvedProfile,
};
use forge_model::load_ai_config;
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
            ("api-minimal", BUNDLE_API_MINIMAL),
            ("worker", BUNDLE_WORKER),
        ],
    }
}

/// Fail closed when `[ai]` is present but invalid (Plan 3A).
pub fn validate_ai_section(profile_toml: &str) -> Result<(), String> {
    let manifest: ProfileManifest = toml::from_str(profile_toml)
        .map_err(|e| format!("parse profile for [ai]: {e}"))?;
    load_ai_config(&manifest).map_err(|e| format!("[ai] config: {e}"))?;
    Ok(())
}

/// Resolve the boot profile: `--profile` > `FORGE_PROFILE_DIR` > embedded admin.
pub fn load_boot_profile(
    profile_cli: Option<PathBuf>,
    bundles_cli: Option<PathBuf>,
) -> Result<ResolvedProfile, String> {
    // Embedded admin always carries the product `[ai]` policy — validate once at boot.
    validate_ai_section(ADMIN_PROFILE_TOML)?;
    let source = select_profile_source(profile_cli, bundles_cli);
    load_resolved(source, admin_embedded())
}

/// Format for `--check-profile`.
pub fn check_profile_text(
    profile_cli: Option<PathBuf>,
    bundles_cli: Option<PathBuf>,
) -> Result<String, String> {
    let resolved = load_boot_profile(profile_cli, bundles_cli)?;
    Ok(dump_profile(&resolved))
}
