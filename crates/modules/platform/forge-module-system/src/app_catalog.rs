//! Boot-time application catalog (ADR-030 §4, flat nav).
//!
//! An application is **not** a menu node: each enabled `ModuleKind::App` (plus
//! the built-in platform application owned by `forge.module.system`) contributes
//! an [`ApplicationSurface`]. Menu rows associate to an application through
//! [`resolve_menu_app_key`] (owner → app_key, with ancestor fallback for
//! admin-created rows that have no owner).
//!
//! `ModuleKind::Internal` modules never appear in the catalog and cannot be
//! granted.

use crate::catalog::MenuRecord;
use forge_admin_runtime::ApplicationSurface;
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const APP_KEY_PREFIX: &str = "forge.app.";
/// Built-in platform application (`forge.module.system` is its owner).
pub const PLATFORM_APP_KEY: &str = "forge.app.platform";

const PLATFORM_MODULE_ID: &str = "forge.module.system";
const MODULE_PREFIX: &str = "forge.module.";
const HOST_PREFIX: &str = "forge.host.";

/// Derive an `app_key` from a module id (`forge.module.mall` → `forge.app.mall`).
///
/// `forge.module.system` is the platform owner and maps to
/// [`PLATFORM_APP_KEY`] (not `forge.app.system`). Host-owned ids
/// (`forge.host.*`) derive nothing here — use [`app_key_for_owner`].
pub fn app_key_for_module(module_id: &str) -> Option<String> {
    if module_id == PLATFORM_MODULE_ID {
        return Some(PLATFORM_APP_KEY.into());
    }
    module_id
        .strip_prefix(MODULE_PREFIX)
        .filter(|name| !name.is_empty() && !name.contains('.'))
        .map(|name| format!("{APP_KEY_PREFIX}{name}"))
}

/// The application an owning module's Admin surfaces belong to.
///
/// - `App` → itself
/// - `Hosted` → its host application (the first resolvable host)
/// - `Platform` → [`PLATFORM_APP_KEY`]
/// - `Internal` → the platform application (infrastructure surfaces; never
///   grantable on their own)
/// - `forge.host.*` → [`PLATFORM_APP_KEY`]
pub fn app_key_for_owner<F>(module_id: &str, mut describe: F) -> Result<Option<String>, String>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    if module_id.starts_with(HOST_PREFIX) {
        return Ok(Some(PLATFORM_APP_KEY.into()));
    }
    let Some(descriptor) = describe(module_id) else {
        return Ok(None);
    };
    match descriptor.module_kind {
        ModuleKind::App => Ok(app_key_for_module(module_id)),
        ModuleKind::Platform | ModuleKind::Internal => Ok(Some(PLATFORM_APP_KEY.into())),
        ModuleKind::Hosted => {
            for host in &descriptor.hosts {
                match describe(host.as_str()) {
                    Some(host_descriptor) => match host_descriptor.module_kind {
                        ModuleKind::App => return Ok(app_key_for_module(host.as_str())),
                        ModuleKind::Platform => return Ok(Some(PLATFORM_APP_KEY.into())),
                        ModuleKind::Hosted | ModuleKind::Internal => continue,
                    },
                    None => continue,
                }
            }
            Err(format!(
                "hosted module `{module_id}` has no resolvable host application"
            ))
        }
    }
}

/// One grantable application as the login / picker surface sees it.
#[derive(Debug, Clone, Serialize)]
pub struct AppEntry {
    pub app_key: String,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub sort: i32,
    /// Landing path after login / pick / switch (never a platform-only fallback).
    pub home_path: String,
    pub platform: bool,
    /// Owning module id (`forge.module.<name>`); Internal modules never appear.
    pub owner_id: String,
}

impl AppEntry {
    /// Wire shape of the login / switch responses.
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "app_key": self.app_key,
            "title": self.title,
            "icon": self.icon,
            "home_path": self.home_path,
        })
    }
}

/// Immutable application catalog resolved at boot.
#[derive(Debug, Clone, Default)]
pub struct AppCatalog {
    entries: Vec<AppEntry>,
    by_key: BTreeMap<String, usize>,
    /// owner module / host id → app_key (includes `forge.host.*` via prefix).
    owner_app_keys: BTreeMap<String, String>,
}

pub type SharedAppCatalog = std::sync::Arc<AppCatalog>;

impl AppCatalog {
    /// Derive the catalog from enabled descriptors and explicit surfaces.
    pub fn build(
        descriptors: &[ModuleDescriptor],
        surfaces: &[(String, ApplicationSurface)],
    ) -> Result<Self, String> {
        let enabled: HashMap<&str, &ModuleDescriptor> = descriptors
            .iter()
            .map(|descriptor| (descriptor.id.as_str(), descriptor))
            .collect();
        let surface_by_owner: HashMap<&str, &ApplicationSurface> = surfaces
            .iter()
            .map(|(owner, surface)| (owner.as_str(), surface))
            .collect();

        let mut entries: Vec<AppEntry> = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();

        let mut push_entry = |owner_id: &str, app_key: String, platform: bool| -> Result<(), String> {
            let surface = surface_by_owner.get(owner_id).ok_or_else(|| {
                format!("application owner `{owner_id}` has no ApplicationSurface")
            })?;
            let home_path = surface.home_path.trim();
            if home_path.is_empty() {
                return Err(format!(
                    "application `{app_key}` declares an empty home_path"
                ));
            }
            if !seen_keys.insert(app_key.clone()) {
                return Err(format!("duplicate application key `{app_key}`"));
            }
            entries.push(AppEntry {
                app_key,
                title: surface.title.clone(),
                title_i18n: surface.title_i18n.clone(),
                icon: surface.icon.clone(),
                sort: surface.sort,
                home_path: home_path.to_string(),
                platform,
                owner_id: owner_id.to_string(),
            });
            Ok(())
        };

        if enabled.contains_key(PLATFORM_MODULE_ID) {
            push_entry(PLATFORM_MODULE_ID, PLATFORM_APP_KEY.into(), true)?;
        }

        for descriptor in descriptors {
            if descriptor.module_kind != ModuleKind::App {
                continue;
            }
            let Some(key) = app_key_for_module(descriptor.id.as_str()) else {
                return Err(format!(
                    "app module `{}` derives no application key",
                    descriptor.id
                ));
            };
            push_entry(descriptor.id.as_str(), key, false)?;
        }

        entries.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.app_key.cmp(&b.app_key)));

        let mut owner_app_keys = BTreeMap::new();
        let mut describe = |id: &str| enabled.get(id).map(|d| (*d).clone());
        for descriptor in descriptors {
            match app_key_for_owner(descriptor.id.as_str(), &mut describe) {
                Ok(Some(key)) => {
                    owner_app_keys.insert(descriptor.id.as_str().to_string(), key);
                }
                Ok(None) => {}
                Err(_) => {
                    // Hosted module whose host is neither compiled nor enabled: it
                    // is not grantable and owns no menus. Boot preflight
                    // (`preflight_module_kinds`) owns the fail-closed decision; the
                    // read-only catalog still lists it with `all_hosts_enabled=false`.
                }
            }
        }

        let by_key = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.app_key.clone(), index))
            .collect();
        Ok(Self {
            entries,
            by_key,
            owner_app_keys,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, app_key: &str) -> Option<&AppEntry> {
        self.by_key.get(app_key).map(|index| &self.entries[*index])
    }

    pub fn contains(&self, app_key: &str) -> bool {
        self.by_key.contains_key(app_key)
    }

    pub fn entries(&self) -> &[AppEntry] {
        &self.entries
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|entry| entry.app_key.as_str())
    }

    /// Catalog entries for `keys`, in catalog order (unknown keys are ignored).
    pub fn granted_entries(&self, keys: &BTreeSet<String>) -> Vec<&AppEntry> {
        self.entries
            .iter()
            .filter(|entry| keys.contains(&entry.app_key))
            .collect()
    }

    /// Resolve an owning module / host id to an application key.
    pub fn app_key_for_menu_owner(&self, owner_id: &str) -> Option<&str> {
        if owner_id.starts_with(HOST_PREFIX) {
            return Some(PLATFORM_APP_KEY);
        }
        self.owner_app_keys.get(owner_id).map(String::as_str)
    }
}

/// Resolve which owning module / host id a menu row belongs to.
///
/// Seed / module rows use `owner_id`. Admin-created rows (`owner_id = None`)
/// inherit the nearest ancestor that has an owner. Unresolvable → `None`
/// (fail closed). Shared ancestor walk behind [`resolve_menu_app_key`].
pub fn resolve_menu_owner_id(
    menu_id: &str,
    owner_id: Option<&str>,
    parent_id: Option<&str>,
    by_id: &HashMap<String, MenuRecord>,
) -> Option<String> {
    if let Some(owner) = owner_id.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(owner.to_string());
    }
    let mut cursor = parent_id;
    let mut seen = HashSet::new();
    seen.insert(menu_id.to_string());
    while let Some(parent) = cursor {
        if !seen.insert(parent.to_string()) {
            return None;
        }
        let row = by_id.get(parent)?;
        if let Some(owner) = row
            .owner_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(owner.to_string());
        }
        cursor = row.parent_id.as_deref();
    }
    None
}

/// Resolve which application a menu row belongs to.
///
/// The owning module / host id ([`resolve_menu_owner_id`]) mapped through the
/// catalog. Unresolvable owner → `None` (fail closed).
pub fn resolve_menu_app_key(
    menu_id: &str,
    owner_id: Option<&str>,
    parent_id: Option<&str>,
    by_id: &HashMap<String, MenuRecord>,
    catalog: &AppCatalog,
) -> Option<String> {
    let owner = resolve_menu_owner_id(menu_id, owner_id, parent_id, by_id)?;
    catalog.app_key_for_menu_owner(&owner).map(str::to_string)
}

fn menu_index(menus: &[MenuRecord]) -> HashMap<String, MenuRecord> {
    menus
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect()
}

/// Single membership predicate shared by [`filter_menus_by_app`],
/// [`filter_menus_by_apps`] and [`filter_menu_ids_by_apps`].
fn menu_in_apps(
    menu: &MenuRecord,
    by_id: &HashMap<String, MenuRecord>,
    app_keys: &BTreeSet<String>,
    catalog: &AppCatalog,
) -> bool {
    resolve_menu_app_key(
        menu.id.as_str(),
        menu.owner_id.as_deref(),
        menu.parent_id.as_deref(),
        by_id,
        catalog,
    )
    .is_some_and(|key| app_keys.contains(&key))
}

/// Keep menus whose resolved application equals `app_key`.
pub fn filter_menus_by_app(
    menus: Vec<MenuRecord>,
    app_key: &str,
    catalog: &AppCatalog,
) -> Vec<MenuRecord> {
    let mut keys = BTreeSet::new();
    keys.insert(app_key.to_string());
    filter_menus_by_apps(menus, &keys, catalog)
}

/// Keep menus whose resolved application is in `app_keys` (a product's own
/// application set; no per-user grant participates).
pub fn filter_menus_by_apps(
    menus: Vec<MenuRecord>,
    app_keys: &BTreeSet<String>,
    catalog: &AppCatalog,
) -> Vec<MenuRecord> {
    let by_id = menu_index(&menus);
    menus
        .into_iter()
        .filter(|menu| menu_in_apps(menu, &by_id, app_keys, catalog))
        .collect()
}

/// Ids (sorted, de-duplicated) of the menus whose resolved application is in
/// `app_keys`.
///
/// Same predicate as [`filter_menus_by_apps`], for callers that only need the
/// ids (role menu ceilings) and hold the menu rows by reference.
pub fn filter_menu_ids_by_apps(
    menus: &[MenuRecord],
    app_keys: &BTreeSet<String>,
    catalog: &AppCatalog,
) -> Vec<String> {
    let by_id = menu_index(menus);
    let ids: BTreeSet<String> = menus
        .iter()
        .filter(|menu| menu_in_apps(menu, &by_id, app_keys, catalog))
        .map(|menu| menu.id.clone())
        .collect();
    ids.into_iter().collect()
}

/// Host-owned switch consumed by login / menus: `ui.multi_app.enabled`.
pub trait AppAccessPolicy: Send + Sync {
    fn multi_app_enabled<'a>(
        &'a self,
        tenant: Option<&'a str>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>> + Send + 'a>>;
}

pub type SharedAppAccessPolicy = std::sync::Arc<dyn AppAccessPolicy>;

/// Deployment switch off (ADR-030 default): single-application binding rules.
#[derive(Debug, Clone, Copy, Default)]
pub struct SingleAppPolicy;

impl AppAccessPolicy for SingleAppPolicy {
    fn multi_app_enabled<'a>(
        &'a self,
        _tenant: Option<&'a str>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>> + Send + 'a>>
    {
        Box::pin(async { Ok(false) })
    }
}

/// Fixed-value policy for tests / examples.
#[derive(Debug, Clone, Copy, Default)]
pub struct MemoryAppAccessPolicy(pub bool);

impl AppAccessPolicy for MemoryAppAccessPolicy {
    fn multi_app_enabled<'a>(
        &'a self,
        _tenant: Option<&'a str>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>> + Send + 'a>>
    {
        let enabled = self.0;
        Box::pin(async move { Ok(enabled) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::{i18n_map, ShellIncludes};

    fn descriptor(id: &'static str, kind: ModuleKind) -> ModuleDescriptor {
        ModuleDescriptor::new(id).module_kind(kind)
    }

    fn surface(title: &str, home: &str, sort: i32) -> ApplicationSurface {
        ApplicationSurface {
            title: title.into(),
            title_i18n: i18n_map(title, title),
            icon: Some("ri:apps-line".into()),
            sort,
            home_path: home.into(),
            includes: ShellIncludes::default(),
        }
    }

    fn platform_and_mall() -> Vec<ModuleDescriptor> {
        vec![
            descriptor("forge.module.system", ModuleKind::Platform),
            descriptor("forge.module.mall", ModuleKind::App),
        ]
    }

    fn menu(id: &str, parent: Option<&str>, owner: Option<&str>) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            menu_type: "menu".into(),
            owner_id: owner.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn catalog_from_surfaces() {
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("平台管理", "/dashboard", 900),
            ),
            ("forge.module.mall".into(), surface("商城", "/biz/mall", 10)),
        ];
        let catalog = AppCatalog::build(&platform_and_mall(), &surfaces).expect("catalog");
        assert_eq!(catalog.entries().len(), 2);
        assert_eq!(
            catalog.get("forge.app.mall").unwrap().home_path,
            "/biz/mall"
        );
        assert_eq!(catalog.get("forge.app.platform").unwrap().title, "平台管理");
        assert_eq!(
            catalog.app_key_for_menu_owner("forge.module.mall"),
            Some("forge.app.mall")
        );
        assert_eq!(
            catalog.app_key_for_menu_owner("forge.host.mcp"),
            Some(PLATFORM_APP_KEY)
        );
    }

    #[test]
    fn missing_app_surface_fails() {
        let surfaces = vec![(
            "forge.module.system".into(),
            surface("平台管理", "/dashboard", 900),
        )];
        let err = AppCatalog::build(&platform_and_mall(), &surfaces).unwrap_err();
        assert!(err.contains("forge.module.mall"), "{err}");
    }

    #[test]
    fn empty_home_path_fails() {
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("平台管理", "/dashboard", 900),
            ),
            ("forge.module.mall".into(), surface("商城", "  ", 10)),
        ];
        let err = AppCatalog::build(&platform_and_mall(), &surfaces).unwrap_err();
        assert!(err.contains("empty home_path"), "{err}");
    }

    #[test]
    fn hosted_owner_maps_to_host_app() {
        let descriptors = vec![
            descriptor("forge.module.system", ModuleKind::Platform),
            descriptor("forge.module.mall", ModuleKind::App),
            descriptor("forge.module.distribution", ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ];
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("平台管理", "/dashboard", 900),
            ),
            ("forge.module.mall".into(), surface("商城", "/biz/mall", 10)),
        ];
        let catalog = AppCatalog::build(&descriptors, &surfaces).unwrap();
        assert_eq!(
            catalog.app_key_for_menu_owner("forge.module.distribution"),
            Some("forge.app.mall")
        );
    }

    #[test]
    fn hosted_route_owner_resolves_to_host_app() {
        let mut describe = |id: &str| match id {
            "forge.module.mall" => Some(descriptor("forge.module.mall", ModuleKind::App)),
            "forge.module.distribution" => Some(
                descriptor("forge.module.distribution", ModuleKind::Hosted)
                    .hosted_by(["forge.module.mall"]),
            ),
            "forge.module.system" => Some(descriptor("forge.module.system", ModuleKind::Platform)),
            _ => None,
        };
        assert_eq!(
            app_key_for_owner("forge.module.distribution", &mut describe)
                .unwrap()
                .as_deref(),
            Some("forge.app.mall")
        );
        assert_eq!(
            app_key_for_owner("forge.host.mcp", &mut describe)
                .unwrap()
                .as_deref(),
            Some(PLATFORM_APP_KEY)
        );
    }

    #[test]
    fn filter_by_owner_and_ancestor_fallback() {
        let descriptors = vec![
            descriptor("forge.module.system", ModuleKind::Platform),
            descriptor("forge.module.mall", ModuleKind::App),
            descriptor("forge.module.distribution", ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        ];
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("平台管理", "/dashboard", 900),
            ),
            ("forge.module.mall".into(), surface("商城", "/biz/mall", 10)),
        ];
        let catalog = AppCatalog::build(&descriptors, &surfaces).unwrap();
        let rows = vec![
            menu("dashboard", None, Some("forge.module.system")),
            menu("system", None, Some("forge.module.system")),
            menu("hand", Some("system"), None),
            menu("biz.mall", None, Some("forge.module.mall")),
            menu("biz.distribution", None, Some("forge.module.distribution")),
            menu("ops.mcp", None, Some("forge.host.mcp")),
            menu("orphan", None, None),
        ];
        let mall = filter_menus_by_app(rows.clone(), "forge.app.mall", &catalog);
        let mut ids: Vec<_> = mall.iter().map(|m| m.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, vec!["biz.distribution", "biz.mall"]);

        let platform = filter_menus_by_app(rows, "forge.app.platform", &catalog);
        let mut ids: Vec<_> = platform.iter().map(|m| m.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, vec!["dashboard", "hand", "ops.mcp", "system"]);
    }

    #[test]
    fn id_filter_matches_record_filter() {
        let descriptors = vec![
            descriptor("forge.module.system", ModuleKind::Platform),
            descriptor("forge.module.mall", ModuleKind::App),
        ];
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("平台管理", "/dashboard", 900),
            ),
            ("forge.module.mall".into(), surface("商城", "/biz/mall", 10)),
        ];
        let catalog = AppCatalog::build(&descriptors, &surfaces).unwrap();
        let rows = vec![
            menu("biz.mall", None, Some("forge.module.mall")),
            menu("mall.orders", Some("biz.mall"), None),
            menu("dashboard", None, Some("forge.module.system")),
            menu("orphan", None, None),
        ];
        let keys: BTreeSet<String> = ["forge.app.mall".to_string()].into_iter().collect();
        let mut by_record: Vec<String> = filter_menus_by_apps(rows.clone(), &keys, &catalog)
            .into_iter()
            .map(|row| row.id)
            .collect();
        by_record.sort();
        assert_eq!(by_record, vec!["biz.mall", "mall.orders"]);
        assert_eq!(
            filter_menu_ids_by_apps(&rows, &keys, &catalog),
            by_record,
            "id filter shares the record filter's predicate and ordering"
        );
    }
}
