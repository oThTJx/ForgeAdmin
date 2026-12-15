//! Boot-time application catalog (ADR-030 §4).
//!
//! An application is **not** a table: each `ModuleKind::App` module contributes
//! exactly one root menu whose id is its `app_key` (`forge.module.mall` →
//! `forge.app.mall`), and every platform module contributes under the built-in
//! `forge.app.platform` root. The catalog is derived from the enabled module
//! descriptors plus the merged menu seeds, so descriptors and menu roots stay
//! the only sources.
//!
//! `ModuleKind::Internal` modules (samples, tracers, process roles) never
//! appear in the catalog and cannot be granted.

use crate::catalog::MenuRecord;
use forge_admin_runtime::MenuSeed;
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const APP_KEY_PREFIX: &str = "forge.app.";
/// Built-in platform application (`forge.module.system` is its owner).
pub const PLATFORM_APP_KEY: &str = "forge.app.platform";

const PLATFORM_MODULE_ID: &str = "forge.module.system";
const MODULE_PREFIX: &str = "forge.module.";

/// Derive an `app_key` from a module id (`forge.module.mall` → `forge.app.mall`).
///
/// `forge.module.system` is the platform owner and maps to
/// [`PLATFORM_APP_KEY`] (not `forge.app.system`). Host-owned ids
/// (`forge.host.*`) derive nothing.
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
pub fn app_key_for_owner<F>(module_id: &str, mut describe: F) -> Result<Option<String>, String>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    if module_id.starts_with("forge.host.") {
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

fn is_app_root_id(id: &str) -> bool {
    id.starts_with(APP_KEY_PREFIX)
        && id.len() > APP_KEY_PREFIX.len()
        && !id[APP_KEY_PREFIX.len()..].contains('.')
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
}

pub type SharedAppCatalog = std::sync::Arc<AppCatalog>;

/// First visible leaf under `root_id` (menus only; dirs and buttons are not
/// landing pages). Order is the seed order `(sort, id)`.
fn first_visible_leaf(root_id: &str, seeds: &[MenuSeed]) -> Option<String> {
    let mut children: HashMap<&str, Vec<&MenuSeed>> = HashMap::new();
    for seed in seeds {
        if let Some(parent) = seed.parent_id.as_deref() {
            children.entry(parent).or_default().push(seed);
        }
    }
    for rows in children.values_mut() {
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    }
    let mut stack: Vec<&MenuSeed> = Vec::new();
    let mut seen = HashSet::new();
    if let Some(rows) = children.get(root_id) {
        stack.extend(rows.iter().rev().copied());
    }
    while let Some(seed) = stack.pop() {
        if !seen.insert(seed.id.as_str()) {
            continue;
        }
        if seed.enabled && seed.visible && seed.menu_type != "dir" && seed.menu_type != "button" {
            if let Some(path) = seed
                .path
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
            {
                return Some(path.to_string());
            }
        }
        if let Some(rows) = children.get(seed.id.as_str()) {
            stack.extend(rows.iter().rev().copied());
        }
    }
    None
}

impl AppCatalog {
    /// Derive the catalog from the **enabled** module descriptors and the merged
    /// menu seeds.
    ///
    /// Fails (boot aborts) when two roots resolve to one key, a root has no
    /// enabled owning module, an enabled `App` module has no root, or a root's id
    /// differs from its owner's derived key.
    pub fn build(descriptors: &[ModuleDescriptor], seeds: &[MenuSeed]) -> Result<Self, String> {
        let enabled: HashMap<&str, &ModuleDescriptor> = descriptors
            .iter()
            .map(|descriptor| (descriptor.id.as_str(), descriptor))
            .collect();

        let mut entries: Vec<AppEntry> = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();
        for seed in seeds.iter().filter(|seed| seed.parent_id.is_none()) {
            if !is_app_root_id(&seed.id) {
                return Err(format!(
                    "menu root `{}` is not an application key (`forge.app.*`)",
                    seed.id
                ));
            }
            let Some(owner) = enabled.get(seed.owner_id.as_str()) else {
                return Err(format!(
                    "application root `{}` has no enabled owning module (`{}`)",
                    seed.id, seed.owner_id
                ));
            };
            let kind = owner.module_kind;
            if matches!(kind, ModuleKind::Internal | ModuleKind::Hosted) {
                return Err(format!(
                    "application root `{}` is owned by a {:?} module (`{}`)",
                    seed.id, kind, seed.owner_id
                ));
            }
            let derived = app_key_for_module(seed.owner_id.as_str()).ok_or_else(|| {
                format!(
                    "application root `{}` owner `{}` derives no app key",
                    seed.id, seed.owner_id
                )
            })?;
            if derived != seed.id {
                return Err(format!(
                    "application root `{}` must be `{derived}` for owner `{}`",
                    seed.id, seed.owner_id
                ));
            }
            if !seen_keys.insert(seed.id.clone()) {
                return Err(format!("duplicate application key `{}`", seed.id));
            }
            let home_path = seed
                .redirect
                .as_deref()
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(str::to_string)
                .or_else(|| first_visible_leaf(&seed.id, seeds))
                .ok_or_else(|| {
                    format!(
                        "application `{}` declares no home path (redirect or visible leaf)",
                        seed.id
                    )
                })?;
            entries.push(AppEntry {
                app_key: seed.id.clone(),
                title: seed.title.clone(),
                title_i18n: seed.title_i18n.clone(),
                icon: seed.icon.clone(),
                sort: seed.sort,
                home_path,
                platform: seed.id == PLATFORM_APP_KEY,
                owner_id: seed.owner_id.clone(),
            });
        }
        entries.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.app_key.cmp(&b.app_key)));

        // Every enabled App module owns exactly one root (already enforced above
        // when present); a missing root is a composition bug.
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
            if !seen_keys.contains(&key) {
                return Err(format!(
                    "enabled app module `{}` has no `{key}` menu root",
                    descriptor.id
                ));
            }
        }

        let by_key = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.app_key.clone(), index))
            .collect();
        Ok(Self { entries, by_key })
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
}

/// Host-owned switch consumed by login / menus: `ui.multi_app.enabled`.
///
/// The value comes from the single MT2 settings surface
/// (`SettingsService::bool`); the host wires that service behind this port so
/// `forge-module-system` owns no second settings code and no settings dependency.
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

/// Keep only the bound application's subtree (root included).
/// Fail closed: a menu whose ancestor chain is broken, cyclic, or roots outside
/// `app_key` is dropped. Structural ancestors are the root chain itself, so the
/// bound root is retained even when RBAC granted nothing.
pub fn filter_menus_by_app(menus: Vec<MenuRecord>, app_key: &str) -> Vec<MenuRecord> {
    let by_id: HashMap<String, MenuRecord> = menus
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();

    fn root_of<'a>(id: &'a str, by_id: &'a HashMap<String, MenuRecord>) -> Option<&'a str> {
        let mut cursor = id;
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(cursor) {
                return None;
            }
            let menu = by_id.get(cursor)?;
            match menu.parent_id.as_deref() {
                None => return Some(menu.id.as_str()),
                Some(parent) => cursor = parent,
            }
        }
    }

    menus
        .into_iter()
        .filter(|menu| {
            root_of(menu.id.as_str(), &by_id)
                .map(|root| root == app_key)
                .unwrap_or(false)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::i18n_map;

    fn descriptor(id: &'static str, kind: ModuleKind) -> ModuleDescriptor {
        ModuleDescriptor::new(id).module_kind(kind)
    }

    fn seed(id: &str, parent: Option<&str>, owner: &str) -> MenuSeed {
        MenuSeed {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            title_i18n: i18n_map(id, id),
            menu_type: if parent.is_none() { "dir" } else { "menu" }.into(),
            path: parent.map(|_| format!("/{id}")),
            sort: 1,
            owner_id: owner.into(),
            icon: Some("ri:apps-line".into()),
            ..MenuSeed::default()
        }
    }

    fn platform_and_mall() -> Vec<ModuleDescriptor> {
        vec![
            descriptor("forge.module.system", ModuleKind::Platform),
            descriptor("forge.module.mall", ModuleKind::App),
        ]
    }

    #[test]
    fn derives_catalog_from_roots_and_home_paths() {
        let seeds = vec![
            MenuSeed {
                redirect: Some("/dashboard".into()),
                ..seed("forge.app.platform", None, "forge.module.system")
            },
            seed(
                "dashboard",
                Some("forge.app.platform"),
                "forge.module.system",
            ),
            MenuSeed {
                redirect: Some("/biz/mall".into()),
                ..seed("forge.app.mall", None, "forge.module.mall")
            },
            seed("biz.mall", Some("forge.app.mall"), "forge.module.mall"),
        ];
        let catalog = AppCatalog::build(&platform_and_mall(), &seeds).expect("catalog");
        assert_eq!(catalog.entries().len(), 2);
        let mall = catalog.get("forge.app.mall").expect("mall");
        assert_eq!(mall.home_path, "/biz/mall");
        assert!(!mall.platform);
        let platform = catalog.get("forge.app.platform").expect("platform");
        assert_eq!(platform.home_path, "/dashboard");
        assert!(platform.platform);
    }

    #[test]
    fn home_path_falls_back_to_first_visible_leaf() {
        let seeds = vec![
            MenuSeed {
                redirect: None,
                ..seed("forge.app.mall", None, "forge.module.mall")
            },
            seed("biz.mall", Some("forge.app.mall"), "forge.module.mall"),
        ];
        let catalog =
            AppCatalog::build(&[descriptor("forge.module.mall", ModuleKind::App)], &seeds)
                .expect("catalog");
        assert_eq!(
            catalog.get("forge.app.mall").unwrap().home_path,
            "/biz.mall"
        );
    }

    #[test]
    fn app_module_without_root_fails() {
        let seeds = vec![MenuSeed {
            redirect: Some("/dashboard".into()),
            ..seed("forge.app.platform", None, "forge.module.system")
        }];
        let err = AppCatalog::build(&platform_and_mall(), &seeds).unwrap_err();
        assert!(err.contains("forge.app.mall"), "{err}");
    }

    #[test]
    fn root_without_enabled_owner_fails() {
        let seeds = vec![MenuSeed {
            redirect: Some("/dashboard".into()),
            ..seed("forge.app.platform", None, "forge.module.system")
        }];
        let err = AppCatalog::build(&[descriptor("forge.module.mall", ModuleKind::App)], &seeds)
            .unwrap_err();
        assert!(err.contains("no enabled owning module"), "{err}");
    }

    #[test]
    fn root_key_must_match_owner() {
        let seeds = vec![
            MenuSeed {
                redirect: Some("/dashboard".into()),
                ..seed("forge.app.platform", None, "forge.module.system")
            },
            MenuSeed {
                redirect: Some("/biz/mall".into()),
                ..seed("forge.app.cms", None, "forge.module.mall")
            },
        ];
        let err = AppCatalog::build(&platform_and_mall(), &seeds).unwrap_err();
        assert!(err.contains("must be `forge.app.mall`"), "{err}");
    }

    #[test]
    fn internal_and_hosted_roots_fail() {
        for kind in [ModuleKind::Internal, ModuleKind::Hosted] {
            let seeds = vec![MenuSeed {
                redirect: Some("/x".into()),
                ..seed("forge.app.mall", None, "forge.module.mall")
            }];
            let err =
                AppCatalog::build(&[descriptor("forge.module.mall", kind)], &seeds).unwrap_err();
            assert!(err.contains("owned by a"), "{err}");
        }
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
            app_key_for_owner("forge.module.system", &mut describe)
                .unwrap()
                .as_deref(),
            Some(PLATFORM_APP_KEY)
        );
        assert_eq!(
            app_key_for_owner("forge.host.mcp", &mut describe)
                .unwrap()
                .as_deref(),
            Some(PLATFORM_APP_KEY)
        );
        assert!(app_key_for_owner("forge.module.ghost", &mut describe)
            .unwrap()
            .is_none());
    }

    #[test]
    fn menu_filter_keeps_only_the_bound_subtree() {
        let menu = |id: &str, parent: Option<&str>| MenuRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            menu_type: "menu".into(),
            ..Default::default()
        };
        let rows = vec![
            menu("forge.app.platform", None),
            menu("dashboard", Some("forge.app.platform")),
            menu("forge.app.mall", None),
            menu("biz.mall", Some("forge.app.mall")),
            menu("biz.distribution", Some("forge.app.mall")),
            menu("orphan", Some("missing.root")),
        ];
        let mall = filter_menus_by_app(rows.clone(), "forge.app.mall");
        let ids: Vec<&str> = mall.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["forge.app.mall", "biz.mall", "biz.distribution"]);

        let platform = filter_menus_by_app(rows, "forge.app.platform");
        let ids: Vec<&str> = platform.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["forge.app.platform", "dashboard"]);
        assert!(
            !ids.contains(&"biz.mall"),
            "no cross-app leakage into the platform tree"
        );
    }
}
