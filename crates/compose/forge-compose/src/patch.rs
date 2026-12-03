use crate::error::{ComposeError, ComposeResult};
use crate::types::{BundleManifest, ModuleRow, ProfileManifest, ResolvedProfile};
use std::collections::BTreeMap;
use std::path::Path;

/// Apply ordered module rows with replace-by-id semantics onto `base`.
///
/// Later patches replace earlier rows with the same `id` (whole-row replace).
/// Relative order of first appearance is preserved; disabled rows are dropped.
pub fn apply_patches(base: &[ModuleRow], patches: &[ModuleRow]) -> Vec<ModuleRow> {
    let mut out: Vec<ModuleRow> = base.to_vec();
    for patch in patches {
        if let Some(pos) = out.iter().position(|row| row.id == patch.id) {
            out[pos] = patch.clone();
        } else {
            out.push(patch.clone());
        }
    }
    out.into_iter().filter(|row| row.enable).collect()
}

pub fn load_bundle_file(path: impl AsRef<Path>) -> ComposeResult<BundleManifest> {
    let raw = std::fs::read_to_string(path)?;
    Ok(toml::from_str(&raw)?)
}

pub fn load_profile_file(path: impl AsRef<Path>) -> ComposeResult<ProfileManifest> {
    let raw = std::fs::read_to_string(path)?;
    Ok(toml::from_str(&raw)?)
}

/// Resolve a profile by loading named bundles from `bundles_dir`.
pub fn resolve_profile(
    profile: &ProfileManifest,
    bundles_dir: impl AsRef<Path>,
) -> ComposeResult<ResolvedProfile> {
    let mut rows: Vec<ModuleRow> = Vec::new();
    for name in &profile.bundles {
        let path = bundles_dir.as_ref().join(format!("{name}.bundle.toml"));
        let bundle = load_bundle_file(&path)?;
        rows = apply_patches(&rows, &bundle.modules);
    }
    rows = apply_patches(&rows, &profile.modules);
    Ok(ResolvedProfile {
        name: profile.name.clone(),
        modules: rows,
    })
}

/// Human-readable dump of the resolved module tree (dsh `--dump-config` analogue).
pub fn dump_profile(resolved: &ResolvedProfile) -> String {
    let mut out = format!("profile: {}\nmodules:\n", resolved.name);
    for row in &resolved.modules {
        out.push_str(&format!(
            "  - id={} module={} enable={}\n",
            row.id, row.module, row.enable
        ));
    }
    out
}

/// Preflight: unknown modules + seam provides/requires using descriptor callbacks.
pub fn preflight_seams<F>(
    resolved: &ResolvedProfile,
    mut describe: F,
) -> ComposeResult<()>
where
    F: FnMut(&str) -> Option<forge_kernel::module::ModuleDescriptor>,
{
    let mut providers: BTreeMap<String, String> = BTreeMap::new();
    for row in &resolved.modules {
        let Some(desc) = describe(&row.module) else {
            return Err(ComposeError::UnknownModule(row.module.clone()));
        };
        for seam in &desc.provides {
            if let Some(prev) = providers.insert(seam.clone(), desc.id.0.to_string()) {
                return Err(ComposeError::DuplicateSeam {
                    seam: seam.clone(),
                    left: prev,
                    right: desc.id.0.to_string(),
                });
            }
        }
    }
    for row in &resolved.modules {
        let desc = describe(&row.module).expect("checked");
        for seam in &desc.requires {
            if !providers.contains_key(seam) {
                return Err(ComposeError::MissingSeam {
                    module: desc.id.0.to_string(),
                    seam: seam.clone(),
                });
            }
        }
    }
    Ok(())
}
