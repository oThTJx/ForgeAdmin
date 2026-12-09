//! In-memory profile resolution (no repository tree required).

use crate::error::{ComposeError, ComposeResult};
use crate::patch::{load_bundle_file, load_profile_file, resolve_from_parts, resolve_with_catalog};
use crate::types::{BundleManifest, ProfileManifest, ResolvedProfile};
use forge_kernel::module::ModuleDescriptor;
use std::path::{Path, PathBuf};

/// Static profile + named bundle TOML snippets compiled into the binary.
#[derive(Debug, Clone, Copy)]
pub struct EmbeddedProfile {
    pub profile_toml: &'static str,
    pub bundles: &'static [(&'static str, &'static str)],
}

/// Where bundle TOML is loaded from when resolving a file profile.
#[derive(Debug, Clone)]
pub enum BundleSource {
    Embedded,
    Dir(PathBuf),
}

/// How the host selects a profile at boot / `--check-profile`.
#[derive(Debug, Clone)]
pub enum ProfileSource {
    Embedded,
    Dir(PathBuf),
    File {
        profile: PathBuf,
        bundles: BundleSource,
    },
}

/// Parse and resolve an embedded profile without touching the filesystem.
pub fn resolve_embedded(embedded: EmbeddedProfile) -> ComposeResult<ResolvedProfile> {
    let profile: ProfileManifest = toml::from_str(embedded.profile_toml)?;
    let bundles = parse_embedded_bundles(embedded.bundles)?;
    resolve_from_parts(profile, &bundles)
}

fn parse_embedded_bundles(
    bundles: &[(&'static str, &'static str)],
) -> ComposeResult<Vec<BundleManifest>> {
    let mut out = Vec::with_capacity(bundles.len());
    for &(name, raw) in bundles {
        let mut bundle: BundleManifest = toml::from_str(raw)?;
        if bundle.name.is_empty() {
            bundle.name = name.to_string();
        } else if bundle.name != name {
            return Err(ComposeError::Message(format!(
                "embedded bundle key `{name}` does not match TOML name `{}`",
                bundle.name
            )));
        }
        out.push(bundle);
    }
    Ok(out)
}

fn load_bundles_dir(dir: &Path) -> ComposeResult<Vec<BundleManifest>> {
    let mut out = Vec::new();
    let entries = std::fs::read_dir(dir)?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !file_name.ends_with(".bundle.toml") {
            continue;
        }
        out.push(load_bundle_file(&path)?);
    }
    Ok(out)
}

fn bundles_for_source(
    source: &BundleSource,
    embedded: EmbeddedProfile,
) -> ComposeResult<Vec<BundleManifest>> {
    match source {
        BundleSource::Embedded => parse_embedded_bundles(embedded.bundles),
        BundleSource::Dir(dir) => load_bundles_dir(dir),
    }
}

/// Resolve a profile from CLI/env selection, using `embedded` as the default payload.
pub fn load_resolved(
    source: ProfileSource,
    embedded: EmbeddedProfile,
) -> Result<ResolvedProfile, String> {
    match source {
        ProfileSource::Embedded => {
            resolve_embedded(embedded).map_err(|e| format!("resolve embedded profile: {e}"))
        }
        ProfileSource::Dir(dir) => {
            let profile_path = dir.join("profile.toml");
            let profile = load_profile_file(&profile_path)
                .map_err(|e| format!("load profile {}: {e}", profile_path.display()))?;
            let bundles_dir = dir.join("bundles");
            let bundles = if bundles_dir.is_dir() {
                load_bundles_dir(&bundles_dir)
                    .map_err(|e| format!("load bundles {}: {e}", bundles_dir.display()))?
            } else {
                parse_embedded_bundles(embedded.bundles)
                    .map_err(|e| format!("parse embedded bundles: {e}"))?
            };
            resolve_from_parts(profile, &bundles).map_err(|e| format!("resolve profile: {e}"))
        }
        ProfileSource::File { profile, bundles } => {
            let manifest = load_profile_file(&profile)
                .map_err(|e| format!("load profile {}: {e}", profile.display()))?;
            let loaded =
                bundles_for_source(&bundles, embedded).map_err(|e| format!("load bundles: {e}"))?;
            resolve_from_parts(manifest, &loaded).map_err(|e| format!("resolve profile: {e}"))
        }
    }
}

/// Like [`load_resolved`], but expands required Module dependencies and checks
/// contract versions through `describe` (same path as [`resolve_with_catalog`]).
pub fn load_resolved_with_catalog(
    source: ProfileSource,
    embedded: EmbeddedProfile,
    mut describe: impl FnMut(&str) -> Option<ModuleDescriptor>,
) -> Result<ResolvedProfile, String> {
    match source {
        ProfileSource::Embedded => {
            let profile: ProfileManifest = toml::from_str(embedded.profile_toml)
                .map_err(|e| format!("parse embedded profile: {e}"))?;
            let bundles = parse_embedded_bundles(embedded.bundles)
                .map_err(|e| format!("parse embedded bundles: {e}"))?;
            resolve_with_catalog(&profile, &bundles, &mut describe)
                .map_err(|e| format!("resolve embedded profile: {e}"))
        }
        ProfileSource::Dir(dir) => {
            let profile_path = dir.join("profile.toml");
            let profile = load_profile_file(&profile_path)
                .map_err(|e| format!("load profile {}: {e}", profile_path.display()))?;
            let bundles_dir = dir.join("bundles");
            let bundles = if bundles_dir.is_dir() {
                load_bundles_dir(&bundles_dir)
                    .map_err(|e| format!("load bundles {}: {e}", bundles_dir.display()))?
            } else {
                parse_embedded_bundles(embedded.bundles)
                    .map_err(|e| format!("parse embedded bundles: {e}"))?
            };
            resolve_with_catalog(&profile, &bundles, &mut describe)
                .map_err(|e| format!("resolve profile: {e}"))
        }
        ProfileSource::File { profile, bundles } => {
            let manifest = load_profile_file(&profile)
                .map_err(|e| format!("load profile {}: {e}", profile.display()))?;
            let loaded =
                bundles_for_source(&bundles, embedded).map_err(|e| format!("load bundles: {e}"))?;
            resolve_with_catalog(&manifest, &loaded, &mut describe)
                .map_err(|e| format!("resolve profile: {e}"))
        }
    }
}

/// Select profile source: `--profile` > `FORGE_PROFILE_DIR` > embedded.
///
/// Bundle override: `--bundles-dir` / `FORGE_BUNDLES_DIR` when a file profile is used.
pub fn select_profile_source(
    profile_cli: Option<PathBuf>,
    bundles_cli: Option<PathBuf>,
) -> ProfileSource {
    let bundles_env = std::env::var_os("FORGE_BUNDLES_DIR").map(PathBuf::from);
    let bundles = bundles_cli
        .or(bundles_env)
        .map(BundleSource::Dir)
        .unwrap_or(BundleSource::Embedded);

    if let Some(profile) = profile_cli {
        return ProfileSource::File { profile, bundles };
    }
    if let Some(dir) = std::env::var_os("FORGE_PROFILE_DIR").map(PathBuf::from) {
        return ProfileSource::Dir(dir);
    }
    ProfileSource::Embedded
}
