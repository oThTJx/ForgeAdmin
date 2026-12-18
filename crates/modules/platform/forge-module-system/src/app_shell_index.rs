//! Boot-time shell index: pack includes + owned Admin route allowlists (ADR-030).

use crate::app_catalog::{app_key_for_owner, app_keys_for_owner, AppCatalog};
use forge_admin_runtime::{AdminRouteScope, ApplicationSurface, MenuSeed, ShellPack};
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Resolved pack slice projected into one application's shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellPackProjection {
    pub pack_id: String,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub sort: i32,
    pub menu_ids: Vec<String>,
    pub route_prefixes: Vec<String>,
    /// Required packs cannot be disabled by a product.
    pub required: bool,
}

/// Route prefixes owned by one Hosted feature attached to this application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedRoutePrefix {
    pub feature: String,
    pub prefixes: Vec<String>,
}

/// Per-application shell view used by menu projection and request allowlists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppShellView {
    pub app_key: String,
    pub packs: Vec<ShellPackProjection>,
    pub projected_menu_ids: Vec<String>,
    /// Prefixes owned by the application itself (excluding Hosted features).
    pub own_route_prefixes: Vec<String>,
    /// Hosted features attached to this application and their prefixes.
    pub hosted_route_prefixes: Vec<HostedRoutePrefix>,
    pub allowed_route_prefixes: Vec<String>,
}

impl AppShellView {
    /// Narrow this shell by product-disabled packs and tenant features.
    pub fn effective(&self, disabled: &BTreeSet<String>, features: &BTreeSet<String>) -> Self {
        let packs: Vec<ShellPackProjection> = self
            .packs
            .iter()
            .filter(|pack| pack.required || !disabled.contains(&pack.pack_id))
            .cloned()
            .collect();
        let mut allowed: BTreeSet<String> = self.own_route_prefixes.iter().cloned().collect();
        for pack in &packs {
            allowed.extend(pack.route_prefixes.iter().cloned());
        }
        for hosted in &self.hosted_route_prefixes {
            if features.contains(&hosted.feature) {
                allowed.extend(hosted.prefixes.iter().cloned());
            }
        }
        let mut projected = Vec::new();
        let mut seen = BTreeSet::new();
        for pack in &packs {
            for id in &pack.menu_ids {
                if seen.insert(id.clone()) {
                    projected.push(id.clone());
                }
            }
        }
        Self {
            app_key: self.app_key.clone(),
            packs,
            projected_menu_ids: projected,
            own_route_prefixes: self.own_route_prefixes.clone(),
            hosted_route_prefixes: self.hosted_route_prefixes.clone(),
            allowed_route_prefixes: allowed.into_iter().collect(),
        }
    }
}

/// Immutable index of shell views keyed by `app_key`.
#[derive(Debug, Clone, Default)]
pub struct AppShellIndex {
    by_app: BTreeMap<String, AppShellView>,
}

impl AppShellIndex {
    /// Build an index from pre-resolved views (host/unit tests).
    pub fn from_views(views: impl IntoIterator<Item = AppShellView>) -> Self {
        let mut by_app = BTreeMap::new();
        for view in views {
            by_app.insert(view.app_key.clone(), view);
        }
        Self { by_app }
    }

    pub fn get(&self, app_key: &str) -> Option<&AppShellView> {
        self.by_app.get(app_key)
    }

    pub fn apps(&self) -> impl Iterator<Item = &AppShellView> {
        self.by_app.values()
    }

    pub fn build(
        catalog: &AppCatalog,
        descriptors: &[ModuleDescriptor],
        surfaces: &[(String, ApplicationSurface)],
        packs: &[ShellPack],
        scopes: &[AdminRouteScope],
        menu_seeds: &[MenuSeed],
    ) -> Result<Self, String> {
        let describe_map: HashMap<&str, &ModuleDescriptor> =
            descriptors.iter().map(|d| (d.id.as_str(), d)).collect();
        let mut describe = |id: &str| describe_map.get(id).map(|d| (*d).clone());

        let surface_by_owner: HashMap<&str, &ApplicationSurface> = surfaces
            .iter()
            .map(|(owner, s)| (owner.as_str(), s))
            .collect();

        let mut packs_by_id: BTreeMap<&str, &ShellPack> = BTreeMap::new();
        for pack in packs {
            pack.validate()?;
            if packs_by_id.insert(pack.id.as_str(), pack).is_some() {
                return Err(format!("duplicate shell pack `{}`", pack.id));
            }
            let provider = describe_map.get(pack.provider_id.as_str()).ok_or_else(|| {
                format!(
                    "shell pack `{}`: unknown provider `{}`",
                    pack.id, pack.provider_id
                )
            })?;
            if !matches!(provider.module_kind, ModuleKind::Platform | ModuleKind::App) {
                return Err(format!(
                    "shell pack `{}`: provider `{}` is not Platform/App",
                    pack.id, pack.provider_id
                ));
            }
        }

        let menu_by_id: HashMap<&str, &MenuSeed> =
            menu_seeds.iter().map(|s| (s.id.as_str(), s)).collect();

        let mut owned: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut hosted_owned: BTreeMap<String, Vec<HostedRoutePrefix>> = BTreeMap::new();
        for scope in scopes {
            scope.validate()?;
            let is_hosted = describe_map
                .get(scope.owner_id.as_str())
                .is_some_and(|descriptor| descriptor.module_kind == ModuleKind::Hosted);
            if is_hosted {
                let host_apps = app_keys_for_owner(scope.owner_id.as_str(), &mut describe)?;
                if host_apps.is_empty() {
                    return Err(format!(
                        "admin route scope `{}` resolves no host application",
                        scope.owner_id
                    ));
                }
                for owner_app in host_apps {
                    hosted_owned
                        .entry(owner_app)
                        .or_default()
                        .push(HostedRoutePrefix {
                            feature: scope.owner_id.clone(),
                            prefixes: scope.prefixes.clone(),
                        });
                }
            } else {
                let owner_app = app_key_for_owner(scope.owner_id.as_str(), &mut describe)?
                    .ok_or_else(|| {
                        format!("admin route scope `{}` resolves no app", scope.owner_id)
                    })?;
                owned
                    .entry(owner_app)
                    .or_default()
                    .extend(scope.prefixes.iter().cloned());
            }
        }

        for pack in packs_by_id.values() {
            let provider_app = app_key_for_owner(pack.provider_id.as_str(), &mut describe)?
                .ok_or_else(|| format!("shell pack `{}`: provider resolves no app", pack.id))?;
            for menu_id in &pack.menu_ids {
                let seed = menu_by_id
                    .get(menu_id.as_str())
                    .ok_or_else(|| format!("shell pack `{}`: unknown menu `{menu_id}`", pack.id))?;
                let menu_app = catalog
                    .app_key_for_menu_owner(seed.owner_id.as_str())
                    .ok_or_else(|| {
                        format!(
                            "shell pack `{}`: menu `{menu_id}` owner resolves no app",
                            pack.id
                        )
                    })?;
                if menu_app != provider_app {
                    return Err(format!(
                        "shell pack `{}`: menu `{menu_id}` belongs to `{menu_app}`",
                        pack.id
                    ));
                }
            }
            let provider_prefixes = owned.get(&provider_app).ok_or_else(|| {
                format!("shell pack `{}`: provider app has no route scope", pack.id)
            })?;
            for prefix in &pack.route_prefixes {
                let covered = provider_prefixes
                    .iter()
                    .any(|own| prefix == own || prefix.starts_with(&format!("{own}/")));
                if !covered {
                    return Err(format!(
                        "shell pack `{}`: prefix `{prefix}` outside provider scope",
                        pack.id
                    ));
                }
            }
        }

        let mut by_app = BTreeMap::new();
        for entry in catalog.entries() {
            let surface = surface_by_owner
                .get(entry.owner_id.as_str())
                .ok_or_else(|| format!("application `{}` has no surface", entry.app_key))?;
            let mut resolved: Vec<ShellPackProjection> = Vec::new();
            for id in surface.includes.required {
                let pack = packs_by_id.get(id).ok_or_else(|| {
                    format!(
                        "application `{}`: missing required pack `{id}`",
                        entry.app_key
                    )
                })?;
                resolved.push(projection(pack, true));
            }
            for id in surface.includes.optional {
                if let Some(pack) = packs_by_id.get(id) {
                    resolved.push(projection(pack, false));
                }
            }
            for pack in &resolved {
                let synthetic = format!("shell.embed.{}", pack.pack_id);
                if menu_by_id.contains_key(synthetic.as_str()) {
                    return Err(format!("synthetic dir collision: {synthetic}"));
                }
            }
            resolved.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.pack_id.cmp(&b.pack_id)));
            let mut projected = Vec::new();
            let mut seen = BTreeSet::new();
            for pack in &resolved {
                for id in &pack.menu_ids {
                    if seen.insert(id.clone()) {
                        projected.push(id.clone());
                    }
                }
            }
            let own_route_prefixes: Vec<String> = owned
                .get(&entry.app_key)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .collect();
            let hosted_route_prefixes = hosted_owned.remove(&entry.app_key).unwrap_or_default();
            let mut allowed: BTreeSet<String> = own_route_prefixes.iter().cloned().collect();
            for pack in &resolved {
                allowed.extend(pack.route_prefixes.iter().cloned());
            }
            for hosted in &hosted_route_prefixes {
                allowed.extend(hosted.prefixes.iter().cloned());
            }
            by_app.insert(
                entry.app_key.clone(),
                AppShellView {
                    app_key: entry.app_key.clone(),
                    packs: resolved,
                    projected_menu_ids: projected,
                    own_route_prefixes,
                    hosted_route_prefixes,
                    allowed_route_prefixes: allowed.into_iter().collect(),
                },
            );
        }
        Ok(Self { by_app })
    }
}

fn projection(pack: &ShellPack, required: bool) -> ShellPackProjection {
    ShellPackProjection {
        pack_id: pack.id.clone(),
        title: pack.title.clone(),
        title_i18n: pack.title_i18n.clone(),
        sort: pack.sort,
        menu_ids: pack.menu_ids.clone(),
        route_prefixes: pack.route_prefixes.clone(),
        required,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes, ShellPack};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::collections::BTreeMap;

    fn descriptor(id: &'static str, kind: ModuleKind) -> ModuleDescriptor {
        ModuleDescriptor::new(id).module_kind(kind)
    }

    fn surface(owner: &str, includes: ShellIncludes) -> (String, ApplicationSurface) {
        (
            owner.into(),
            ApplicationSurface {
                title: owner.into(),
                title_i18n: BTreeMap::new(),
                icon: None,
                sort: 1,
                home_path: "/x".into(),
                includes,
            },
        )
    }

    fn seed(id: &str, owner: &str) -> forge_admin_runtime::MenuSeed {
        forge_admin_runtime::MenuSeed {
            id: id.into(),
            owner_id: owner.into(),
            ..Default::default()
        }
    }

    fn scope(owner: &str, prefix: &str) -> forge_admin_runtime::AdminRouteScope {
        forge_admin_runtime::AdminRouteScope {
            owner_id: owner.into(),
            prefixes: vec![prefix.into()],
        }
    }

    fn pack(id: &str, provider: &str, menu: &str, prefix: &str) -> ShellPack {
        ShellPack {
            id: id.into(),
            title: id.into(),
            title_i18n: BTreeMap::new(),
            provider_id: provider.into(),
            menu_ids: vec![menu.into()],
            route_prefixes: vec![prefix.into()],
            sort: 10,
        }
    }

    /// Fixture inputs shared by the shell-index tests.
    type ShellBase = (
        AppCatalog,
        Vec<ModuleDescriptor>,
        Vec<(String, ApplicationSurface)>,
        Vec<forge_admin_runtime::AdminRouteScope>,
        Vec<forge_admin_runtime::MenuSeed>,
    );

    fn base() -> ShellBase {
        let descriptors = vec![
            descriptor("forge.module.system", ModuleKind::Platform),
            descriptor("forge.module.mall", ModuleKind::App),
        ];
        let surfaces = vec![
            surface("forge.module.system", ShellIncludes::default()),
            surface(
                "forge.module.mall",
                ShellIncludes {
                    required: &["identity.staff"],
                    optional: &[],
                },
            ),
        ];
        let catalog = AppCatalog::build(&descriptors, &surfaces).expect("catalog");
        let scopes = vec![
            scope("forge.module.system", "/admin/users"),
            scope("forge.module.mall", "/admin/mall"),
        ];
        let seeds = vec![seed("system.users", "forge.module.system")];
        (catalog, descriptors, surfaces, scopes, seeds)
    }

    #[test]
    fn required_missing_fails() {
        let (catalog, d, s, sc, seeds) = base();
        assert!(AppShellIndex::build(&catalog, &d, &s, &[], &sc, &seeds).is_err());
    }

    #[test]
    fn optional_missing_skips() {
        let (catalog, d, mut s, sc, seeds) = base();
        s[1].1.includes = ShellIncludes {
            required: &[],
            optional: &["content.editorial"],
        };
        let index = AppShellIndex::build(&catalog, &d, &s, &[], &sc, &seeds).expect("index");
        assert!(index.get("forge.app.mall").unwrap().packs.is_empty());
    }

    #[test]
    fn duplicate_pack_fails() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![
            pack(
                "identity.staff",
                "forge.module.system",
                "system.users",
                "/admin/users",
            ),
            pack(
                "identity.staff",
                "forge.module.system",
                "system.users",
                "/admin/users",
            ),
        ];
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn hosted_provider_fails() {
        let (catalog, mut d, s, sc, seeds) = base();
        d.push(
            descriptor("forge.module.distribution", ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        );
        let packs = vec![pack(
            "x",
            "forge.module.distribution",
            "system.users",
            "/admin/users",
        )];
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn foreign_menu_fails() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![pack("x", "forge.module.system", "biz.mall", "/admin/users")];
        let mut seeds = seeds;
        seeds.push(seed("biz.mall", "forge.module.mall"));
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn foreign_prefix_fails() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![pack(
            "identity.staff",
            "forge.module.system",
            "system.users",
            "/admin/mall",
        )];
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn mall_view_gets_owned_and_pack_prefixes() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![pack(
            "identity.staff",
            "forge.module.system",
            "system.users",
            "/admin/users",
        )];
        let index = AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).expect("index");
        let view = index.get("forge.app.mall").unwrap();
        assert!(view
            .allowed_route_prefixes
            .contains(&"/admin/mall".to_string()));
        assert!(view
            .allowed_route_prefixes
            .contains(&"/admin/users".to_string()));
        assert_eq!(
            view.packs[0].route_prefixes,
            vec!["/admin/users".to_string()]
        );
        assert_eq!(view.projected_menu_ids, vec!["system.users".to_string()]);
    }

    #[test]
    fn hosted_scope_prefixes_fold_into_host_app() {
        let (_catalog, mut d, s, mut sc, seeds) = base();
        d.push(
            descriptor("forge.module.distribution", ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        );
        sc.push(scope("forge.module.distribution", "/admin/distribution"));
        let packs = vec![pack(
            "identity.staff",
            "forge.module.system",
            "system.users",
            "/admin/users",
        )];
        let catalog = AppCatalog::build(&d, &s).expect("catalog");
        let index = AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).expect("index");
        let view = index.get("forge.app.mall").unwrap();
        assert!(view
            .allowed_route_prefixes
            .contains(&"/admin/distribution".to_string()));
    }

    #[test]
    fn synthetic_id_collision_fails() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![pack(
            "identity.staff",
            "forge.module.system",
            "system.users",
            "/admin/users",
        )];
        let mut seeds = seeds;
        seeds.push(seed("shell.embed.identity.staff", "forge.module.system"));
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn hosted_prefix_follows_features() {
        use crate::app_shell_index::{AppShellView, HostedRoutePrefix};
        let view = AppShellView {
            app_key: "forge.app.mall".into(),
            packs: vec![],
            projected_menu_ids: vec![],
            own_route_prefixes: vec!["/admin/mall".into()],
            hosted_route_prefixes: vec![HostedRoutePrefix {
                feature: "forge.module.distribution".into(),
                prefixes: vec!["/admin/distribution".into()],
            }],
            allowed_route_prefixes: vec!["/admin/mall".into(), "/admin/distribution".into()],
        };
        let disabled = BTreeSet::new();
        let without = view.effective(&disabled, &BTreeSet::new());
        assert!(!without
            .allowed_route_prefixes
            .contains(&"/admin/distribution".to_string()));
        let mut features = BTreeSet::new();
        features.insert("forge.module.distribution".to_string());
        let with = view.effective(&disabled, &features);
        assert!(with
            .allowed_route_prefixes
            .contains(&"/admin/distribution".to_string()));
    }
}
