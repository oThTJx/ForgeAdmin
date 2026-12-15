use crate::capability_catalog::{
    preflight_capabilities, CapabilityCatalog, CapabilityCatalogError, CapabilityObservation,
};
use crate::error::{ComposeError, ComposeResult};
use crate::types::{BundleManifest, ModuleRow, ProfileManifest, ResolvedProfile};
use forge_kernel::core::ModuleId;
use forge_kernel::module::{
    topological_order, DependencyKind, ModuleDescriptor, ModuleError, ModuleKind,
};
use std::collections::{BTreeMap, BTreeSet};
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

/// Merge patches with replace-by-id, keeping disabled rows for dependency checks.
pub fn apply_patches_keep_disabled(base: &[ModuleRow], patches: &[ModuleRow]) -> Vec<ModuleRow> {
    let mut out: Vec<ModuleRow> = base.to_vec();
    for patch in patches {
        if let Some(pos) = out.iter().position(|row| row.id == patch.id) {
            out[pos] = patch.clone();
        } else {
            out.push(patch.clone());
        }
    }
    out
}

/// Shared merge/patch path with no filesystem access.
pub fn resolve_from_parts(
    profile: ProfileManifest,
    bundles: &[BundleManifest],
) -> ComposeResult<ResolvedProfile> {
    let by_name: BTreeMap<&str, &BundleManifest> =
        bundles.iter().map(|b| (b.name.as_str(), b)).collect();
    let mut rows: Vec<ModuleRow> = Vec::new();
    for name in &profile.bundles {
        let bundle = by_name
            .get(name.as_str())
            .ok_or_else(|| ComposeError::Message(format!("unknown bundle in profile: {name}")))?;
        rows = apply_patches(&rows, &bundle.modules);
    }
    rows = apply_patches(&rows, &profile.modules);
    Ok(ResolvedProfile {
        name: profile.name,
        kind: profile.kind,
        modules: rows,
        ai: profile.ai,
        assistant: profile.assistant,
    })
}

fn merge_profile_rows_keep_disabled(
    profile: &ProfileManifest,
    bundles: &[BundleManifest],
) -> ComposeResult<Vec<ModuleRow>> {
    let by_name: BTreeMap<&str, &BundleManifest> =
        bundles.iter().map(|b| (b.name.as_str(), b)).collect();
    let mut rows: Vec<ModuleRow> = Vec::new();
    for name in &profile.bundles {
        let bundle = by_name
            .get(name.as_str())
            .ok_or_else(|| ComposeError::Message(format!("unknown bundle in profile: {name}")))?;
        rows = apply_patches_keep_disabled(&rows, &bundle.modules);
    }
    Ok(apply_patches_keep_disabled(&rows, &profile.modules))
}

/// Resolve a profile, expand required Module dependencies, check contract
/// versions, and order modules with the Kernel topological sort.
///
/// `enable = false` keeps the row for conflict detection but skips activation.
/// An enabled consumer of a disabled provider fails with
/// [`ComposeError::DisabledDependency`]. Unknown required providers fail with
/// [`ComposeError::MissingDependency`]. Auto-added providers are appended when
/// `describe` can supply their descriptor.
pub fn resolve_with_catalog(
    profile: &ProfileManifest,
    bundles: &[BundleManifest],
    mut describe: impl FnMut(&str) -> Option<ModuleDescriptor>,
) -> ComposeResult<ResolvedProfile> {
    let mut rows = merge_profile_rows_keep_disabled(profile, bundles)?;

    // Expand required dependencies until closed.
    let mut pending: Vec<String> = rows
        .iter()
        .filter(|r| r.enable)
        .map(|r| r.module.clone())
        .collect();
    let mut seen: BTreeSet<String> = pending.iter().cloned().collect();

    while let Some(module_id) = pending.pop() {
        let Some(desc) = describe(&module_id) else {
            return Err(ComposeError::UnknownModule(module_id));
        };
        for dep in &desc.dependencies {
            if dep.kind != DependencyKind::Required {
                continue;
            }
            let dep_id = dep.id.as_str();
            if let Some(row) = rows.iter().find(|r| r.module == dep_id) {
                if !row.enable {
                    return Err(ComposeError::DisabledDependency {
                        module: module_id.clone(),
                        dependency: dep_id.to_string(),
                    });
                }
            } else if describe(dep_id).is_none() {
                return Err(ComposeError::MissingDependency {
                    module: module_id.clone(),
                    dependency: dep_id.to_string(),
                });
            } else {
                rows.push(ModuleRow {
                    id: dep_id.to_string(),
                    module: dep_id.to_string(),
                    enable: true,
                    config: toml::Value::Table(Default::default()),
                });
            }
            if seen.insert(dep_id.to_string()) {
                pending.push(dep_id.to_string());
            }
        }
    }

    // Contract version checks against provider ModuleDescriptor.version.
    let enabled: Vec<ModuleRow> = rows.into_iter().filter(|r| r.enable).collect();
    let mut descriptors = Vec::with_capacity(enabled.len());
    for row in &enabled {
        let Some(desc) = describe(&row.module) else {
            return Err(ComposeError::UnknownModule(row.module.clone()));
        };
        descriptors.push(desc);
    }

    let by_id: BTreeMap<String, &ModuleDescriptor> = descriptors
        .iter()
        .map(|d| (d.id.as_str().to_string(), d))
        .collect();

    for desc in &descriptors {
        for dep in &desc.dependencies {
            if dep.kind != DependencyKind::Required {
                continue;
            }
            let Some(req) = dep.contract_req.as_deref() else {
                continue;
            };
            let Some(provider) = by_id.get(dep.id.as_str()) else {
                return Err(ComposeError::MissingDependency {
                    module: desc.id.as_str().to_string(),
                    dependency: dep.id.as_str().to_string(),
                });
            };
            let req_parsed = semver::VersionReq::parse(req).map_err(|e| {
                ComposeError::Message(format!(
                    "invalid contract requirement `{req}` on {}: {e}",
                    desc.id
                ))
            })?;
            if !req_parsed.matches(&provider.version) {
                return Err(ComposeError::ContractMismatch {
                    module: desc.id.as_str().to_string(),
                    dependency: dep.id.as_str().to_string(),
                    required: req.to_string(),
                    found: provider.version.to_string(),
                });
            }
        }
    }

    let order = topological_order(&descriptors).map_err(map_module_error)?;
    let mut by_module: BTreeMap<String, ModuleRow> =
        enabled.into_iter().map(|r| (r.module.clone(), r)).collect();
    let mut ordered = Vec::with_capacity(order.len());
    for id in order {
        let key = id.as_str().to_string();
        if let Some(row) = by_module.remove(&key) {
            ordered.push(row);
        }
    }
    for (_, row) in by_module {
        ordered.push(row);
    }

    Ok(ResolvedProfile {
        name: profile.name.clone(),
        kind: profile.kind,
        modules: ordered,
        ai: profile.ai.clone(),
        assistant: profile.assistant.clone(),
    })
}

fn map_module_error(err: ModuleError) -> ComposeError {
    match err {
        ModuleError::MissingDependency { module, dependency } => ComposeError::MissingDependency {
            module: module.to_string(),
            dependency: dependency.to_string(),
        },
        other => ComposeError::Message(other.to_string()),
    }
}

/// Resolve a profile by loading named bundles from `bundles_dir`.
pub fn resolve_profile(
    profile: &ProfileManifest,
    bundles_dir: impl AsRef<Path>,
) -> ComposeResult<ResolvedProfile> {
    let mut loaded = Vec::with_capacity(profile.bundles.len());
    for name in &profile.bundles {
        let path = bundles_dir.as_ref().join(format!("{name}.bundle.toml"));
        loaded.push(load_bundle_file(&path)?);
    }
    resolve_from_parts(profile.clone(), &loaded)
}

/// Human-readable dump of the resolved module tree (dsh `--dump-config` analogue).
pub fn dump_profile(resolved: &ResolvedProfile) -> String {
    let kind = match resolved.kind {
        crate::types::HostKind::Admin => "admin",
        crate::types::HostKind::Minimal => "minimal",
    };
    let mut out = format!("profile: {}\nkind: {}\nmodules:\n", resolved.name, kind);
    for row in &resolved.modules {
        out.push_str(&format!(
            "  - id={} module={} enable={}\n",
            row.id, row.module, row.enable
        ));
    }
    out
}

/// Preflight: unknown modules + seam provides/requires using descriptor callbacks.
pub fn preflight_seams<F>(resolved: &ResolvedProfile, mut describe: F) -> ComposeResult<()>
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

/// Preflight ADR-030 R2/R3: every enabled Plugin needs an enabled host chain
/// that terminates at a non-Plugin. A host omitted from `describe` fails closed.
pub fn preflight_module_kinds<F>(resolved: &ResolvedProfile, mut describe: F) -> ComposeResult<()>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    let enabled: BTreeSet<String> = resolved
        .modules
        .iter()
        .filter(|row| row.enable)
        .map(|row| row.module.clone())
        .collect();

    for row in &resolved.modules {
        if !row.enable {
            continue;
        }
        let Some(desc) = describe(&row.module) else {
            return Err(ComposeError::UnknownModule(row.module.clone()));
        };
        // Descriptor R1 must already hold for compiled modules; fail closed here too.
        desc.validate().map_err(|e| ComposeError::Message(e.to_string()))?;
        if desc.module_kind != ModuleKind::Plugin {
            continue;
        }
        let plugin_id = desc.id.0.to_string();
        match find_plugin_host_terminus(&plugin_id, &desc.hosts, &enabled, &mut describe) {
            Ok(()) => {}
            Err(HostChainError::Disabled { hosts }) => {
                return Err(ComposeError::PluginHostDisabled {
                    plugin: plugin_id,
                    hosts,
                });
            }
            Err(HostChainError::Broken { chain }) => {
                return Err(ComposeError::PluginHostChainBroken {
                    plugin: plugin_id,
                    chain,
                });
            }
        }
    }
    Ok(())
}

enum HostChainError {
    Disabled { hosts: String },
    Broken { chain: String },
}

fn find_plugin_host_terminus<F>(
    plugin: &str,
    hosts: &[ModuleId],
    enabled: &BTreeSet<String>,
    describe: &mut F,
) -> Result<(), HostChainError>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    if hosts.is_empty() {
        return Err(HostChainError::Disabled {
            hosts: "(none)".into(),
        });
    }

    let mut saw_enabled_host = false;
    let mut last_chain = String::new();
    for host in hosts {
        let host_id = host.0.to_string();
        if !enabled.contains(&host_id) {
            continue;
        }
        saw_enabled_host = true;
        match walk_host_chain(plugin, &host_id, enabled, describe) {
            Ok(()) => return Ok(()),
            Err(chain) => last_chain = chain,
        }
    }
    if !saw_enabled_host {
        let hosts_fmt = hosts
            .iter()
            .map(|h| h.0.as_ref())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(HostChainError::Disabled { hosts: hosts_fmt });
    }
    Err(HostChainError::Broken { chain: last_chain })
}

fn walk_host_chain<F>(
    plugin: &str,
    start_host: &str,
    enabled: &BTreeSet<String>,
    describe: &mut F,
) -> Result<(), String>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    let mut chain = vec![plugin.to_string(), start_host.to_string()];
    let mut seen: BTreeSet<String> = BTreeSet::from([plugin.to_string(), start_host.to_string()]);
    let mut current = start_host.to_string();

    loop {
        let Some(desc) = describe(&current) else {
            return Err(format!(
                "{} -> (host `{current}` not compiled)",
                chain.join(" -> ")
            ));
        };
        if desc.module_kind != ModuleKind::Plugin {
            return Ok(());
        }
        // Nested plugin: need one of its hosts enabled and terminating.
        let mut advanced = false;
        for next in &desc.hosts {
            let next_id = next.0.to_string();
            if !enabled.contains(&next_id) {
                continue;
            }
            if !seen.insert(next_id.clone()) {
                return Err(format!("{} -> {next_id} (cycle)", chain.join(" -> ")));
            }
            chain.push(next_id.clone());
            current = next_id;
            advanced = true;
            break;
        }
        if !advanced {
            let hosts_fmt = desc
                .hosts
                .iter()
                .map(|h| h.0.as_ref())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "{} (no enabled non-plugin terminus; hosts: {hosts_fmt})",
                chain.join(" -> ")
            ));
        }
    }
}

/// Profile preflight: Seam topo first, then module kinds, then Capability catalog.
///
/// Call after Contribution registration supplies `observations`, and before
/// migrations / listener startup.
pub fn preflight_profile(
    resolved: &ResolvedProfile,
    mut describe: impl FnMut(&str) -> Option<forge_kernel::module::ModuleDescriptor>,
    module_ids: &[ModuleId],
    observations: impl IntoIterator<Item = CapabilityObservation>,
    required_capability_ids: &[&str],
) -> Result<CapabilityCatalog, ComposeError> {
    preflight_seams(resolved, &mut describe)?;
    preflight_module_kinds(resolved, &mut describe)?;
    preflight_capabilities(module_ids, observations, required_capability_ids).map_err(|e| match e {
        CapabilityCatalogError::Code(code, message) => {
            ComposeError::Message(format!("{}: {message}", code.as_code()))
        }
        CapabilityCatalogError::Invalid(message) => {
            ComposeError::Message(format!("capability catalog invalid: {message}"))
        }
    })
}
