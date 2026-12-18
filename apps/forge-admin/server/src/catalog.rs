//! Profile module catalog: `module_id → descriptor` (and enable checks).
//!
//! Descriptors come only from the explicit feature-gated Module registry.

use forge_admin_runtime::MenuSeed;
use forge_compose::ResolvedProfile;
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use forge_module_system::app_catalog::{app_key_for_module, AppCatalog};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const MODULE_PREFIX: &str = "forge.module.";
const HOST_PREFIX: &str = "forge.host.";

/// Descriptor lookup used by `forge_compose::preflight_seams` and docs.
pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    crate::module_registry::entry(module_id).map(|entry| (entry.descriptor)())
}

pub fn enabled(resolved: &ResolvedProfile, module_id: &str) -> bool {
    resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == module_id)
}

/// Fail closed when the resolved profile asks for a module the binary omitted.
pub fn require_feature(resolved: &ResolvedProfile) -> Result<(), String> {
    for row in &resolved.modules {
        if !row.enable {
            continue;
        }
        if crate::module_registry::entry(&row.module).is_none() {
            return Err(format!("module not compiled: {}", row.module));
        }
    }
    Ok(())
}

/// Module ids the resolved profile enables (`enable = true`).
pub fn enabled_module_ids(resolved: &ResolvedProfile) -> BTreeSet<String> {
    resolved
        .modules
        .iter()
        .filter(|row| row.enable)
        .map(|row| row.module.clone())
        .collect()
}

/// Every descriptor the binary compiled (the generated Module registry).
///
/// The single Module table: the application catalog reads it instead of keeping
/// a second list of products.
pub fn compiled_descriptors() -> Vec<ModuleDescriptor> {
    crate::module_registry::ids()
        .into_iter()
        .filter_map(describe)
        .collect()
}

/// One application row of the read-only catalog (ADR-030 §4).
#[derive(Debug, Clone, Serialize)]
pub struct CatalogAppRow {
    pub app_key: String,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    pub icon: Option<String>,
    /// Landing path after login / pick / switch.
    pub home_path: String,
    pub platform: bool,
    /// Enabled by the resolved profile (boot catalog only holds enabled apps).
    pub enabled: bool,
    /// Present in this binary's generated Module registry.
    pub compiled: bool,
}

/// One host requirement of a plugin row.
#[derive(Debug, Clone, Serialize)]
pub struct CatalogHostedHost {
    pub id: String,
    pub title: String,
    pub enabled: bool,
}

/// One plugin row: never an application, always annotated with its hosts.
#[derive(Debug, Clone, Serialize)]
pub struct CatalogHostedRow {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    pub hosts: Vec<CatalogHostedHost>,
    pub enabled: bool,
    pub compiled: bool,
    /// False when any host is not enabled (the profile would be rejected).
    pub all_hosts_enabled: bool,
}

/// Read-only answer to "what does this deployment contain".
#[derive(Debug, Clone, Default, Serialize)]
pub struct AppCatalogView {
    pub apps: Vec<CatalogAppRow>,
    pub hosted: Vec<CatalogHostedRow>,
}

impl AppCatalogView {
    /// Stable wire shape: one `data` envelope, facts only, no toggles.
    pub fn to_wire(&self) -> serde_json::Value {
        serde_json::json!({ "data": self })
    }
}

/// Human label for a module without a menu seed (`forge.module.foo-bar` → `Foo bar`).
fn fallback_title(module_id: &str) -> String {
    let name = module_id
        .strip_prefix(MODULE_PREFIX)
        .or_else(|| module_id.strip_prefix(HOST_PREFIX))
        .unwrap_or(module_id)
        .replace(['-', '_'], " ");
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => module_id.to_string(),
    }
}

/// Title of a module taken from the menu seed it owns (seed order `(sort, id)`).
fn seed_title(seeds: &[MenuSeed], owner: &str) -> Option<(String, BTreeMap<String, String>)> {
    let mut owned: Vec<&MenuSeed> = seeds.iter().filter(|seed| seed.owner_id == owner).collect();
    owned.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    owned
        .first()
        .map(|seed| (seed.title.clone(), seed.title_i18n.clone()))
}

/// Host label: the host application's title when it is an application root,
/// otherwise the host module's own menu seed.
fn host_title(host: &str, apps: &AppCatalog, seeds: &[MenuSeed]) -> String {
    if let Some(key) = app_key_for_module(host) {
        if let Some(entry) = apps.get(&key) {
            return entry.title.clone();
        }
    }
    seed_title(seeds, host)
        .map(|(title, _)| title)
        .unwrap_or_else(|| fallback_title(host))
}

/// Derive the catalog from boot facts only:
/// the boot [`AppCatalog`] (enabled apps), the generated Module registry
/// (compiled descriptors) and the resolved profile (enabled modules).
///
/// `ModuleKind::Internal` modules are never listed (ADR-030 R7). Enablement is
/// not a toggle here: profile / bundle / Cargo features decide it.
pub fn app_catalog_view(
    apps: &AppCatalog,
    descriptors: &[ModuleDescriptor],
    enabled_modules: &BTreeSet<String>,
    seeds: &[MenuSeed],
) -> AppCatalogView {
    let compiled: BTreeSet<&str> = descriptors.iter().map(|row| row.id.as_str()).collect();

    let app_rows: Vec<CatalogAppRow> = apps
        .entries()
        .iter()
        .map(|entry| CatalogAppRow {
            app_key: entry.app_key.clone(),
            title: entry.title.clone(),
            title_i18n: entry.title_i18n.clone(),
            icon: entry.icon.clone(),
            home_path: entry.home_path.clone(),
            platform: entry.platform,
            enabled: enabled_modules.contains(&entry.owner_id),
            compiled: compiled.contains(entry.owner_id.as_str()),
        })
        .collect();

    let mut hosted: Vec<CatalogHostedRow> = descriptors
        .iter()
        .filter(|row| row.module_kind == ModuleKind::Hosted)
        .map(|row| {
            let id = row.id.as_str().to_string();
            let hosts: Vec<CatalogHostedHost> = row
                .hosts
                .iter()
                .map(|host| CatalogHostedHost {
                    id: host.as_str().to_string(),
                    title: host_title(host.as_str(), apps, seeds),
                    enabled: enabled_modules.contains(host.as_str()),
                })
                .collect();
            let (title, title_i18n) = match seed_title(seeds, id.as_str()) {
                Some((title, title_i18n)) => (title, title_i18n),
                None => (fallback_title(id.as_str()), BTreeMap::new()),
            };
            CatalogHostedRow {
                enabled: enabled_modules.contains(id.as_str()),
                compiled: compiled.contains(id.as_str()),
                all_hosts_enabled: !hosts.is_empty() && hosts.iter().all(|host| host.enabled),
                id,
                title,
                title_i18n,
                hosts,
            }
        })
        .collect();
    hosted.sort_by(|a, b| a.id.cmp(&b.id));

    AppCatalogView {
        apps: app_rows,
        hosted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_module_ids_only_keeps_enable_rows() {
        let resolved = forge_compose::resolve_embedded(forge_compose::EmbeddedProfile {
            profile_toml: r#"
name = "t"
kind = "admin"
bundles = []
[[modules]]
id = "system"
module = "forge.module.system"
enable = true
[[modules]]
id = "mall"
module = "forge.module.mall"
enable = false
"#,
            bundles: &[],
        })
        .expect("resolve");
        let ids = enabled_module_ids(&resolved);
        assert!(ids.contains("forge.module.system"));
        assert!(!ids.contains("forge.module.mall"));
    }

    #[test]
    fn fallback_title_humanizes_module_id() {
        assert_eq!(
            fallback_title("forge.module.case-analysis"),
            "Case analysis"
        );
        assert_eq!(fallback_title("forge.host.mcp"), "Mcp");
        assert_eq!(fallback_title("bare"), "Bare");
    }
}
