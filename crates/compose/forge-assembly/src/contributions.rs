use forge_admin_runtime::{
    AdminResourceContribution, AdminRouteScopeContribution, ApplicationSurfaceContribution,
    MenuContribution, MigrationContribution, PermissionContribution, ResourceProviderContribution,
    ShellPackContribution, UiSlotContribution,
};
use forge_analytics::MetricContribution;
use forge_contracts::capability::CapabilityContribution;
use forge_contracts::settings::SettingsKeyContribution;
use forge_jobs::JobHandlerContribution;
use forge_kernel::module::{Module, ModuleResult};
use forge_run::RunKindContribution;
use forge_web_axum::{
    normalize_route_path, MemberRouterContribution, PublicRouterContribution, RouteCatalog,
    RouterContribution,
};
use std::collections::BTreeSet;

/// The fixed set of Module contribution families.
#[derive(Default)]
pub struct ModuleContributions {
    pub public_routes: PublicRouterContribution,
    pub protected_routes: RouterContribution,
    /// Bearer-only member routes (ADR-029); host mounts behind `member_session_required`.
    pub member_routes: MemberRouterContribution,
    pub menus: MenuContribution,
    pub permissions: PermissionContribution,
    pub resources: AdminResourceContribution,
    pub providers: ResourceProviderContribution,
    pub migrations: MigrationContribution,
    pub jobs: JobHandlerContribution,
    pub run_kinds: RunKindContribution,
    pub metrics: MetricContribution,
    pub ui_slots: UiSlotContribution,
    /// Typed settings keys (ADR-031 §6); owned by `forge.module.settings`.
    pub settings: SettingsKeyContribution,
    pub capabilities: Vec<CapabilityContribution>,
    /// Application picker / shell definitions (ADR-030 shell composition).
    pub application_surfaces: ApplicationSurfaceContribution,
    /// Embeddable shell packs (menus + Admin API prefixes).
    pub shell_packs: ShellPackContribution,
    /// Declared ownership of `/admin/*` prefixes (default-deny foundation).
    pub admin_route_scopes: AdminRouteScopeContribution,
}

impl ModuleContributions {
    /// Merge another Module's contributions, rejecting ambiguous identities.
    pub fn merge(&mut self, other: Self) -> ModuleResult<()> {
        ensure_disjoint_route_catalogs(
            "public",
            &self.public_routes.catalog,
            &other.public_routes.catalog,
        )?;
        ensure_disjoint_route_catalogs(
            "protected",
            &self.protected_routes.catalog,
            &other.protected_routes.catalog,
        )?;
        ensure_disjoint_route_catalogs(
            "member",
            &self.member_routes.catalog,
            &other.member_routes.catalog,
        )?;
        self.public_routes.merge(other.public_routes);
        self.protected_routes.merge(other.protected_routes);
        self.member_routes.merge(other.member_routes);
        self.menus.merge(other.menus);
        self.permissions.merge(other.permissions);
        merge_resources(&mut self.resources, other.resources)?;
        merge_providers(&mut self.providers, other.providers)?;
        self.migrations.merge(other.migrations);
        merge_jobs(&mut self.jobs, other.jobs)?;
        self.run_kinds.merge(other.run_kinds);
        self.metrics.merge(other.metrics);
        self.ui_slots.merge(other.ui_slots);
        merge_settings(&mut self.settings, other.settings)?;
        merge_capabilities(&mut self.capabilities, other.capabilities)?;
        merge_application_surfaces(&mut self.application_surfaces, other.application_surfaces)?;
        merge_shell_packs(&mut self.shell_packs, other.shell_packs)?;
        merge_admin_route_scopes(&mut self.admin_route_scopes, other.admin_route_scopes)?;
        Ok(())
    }

    pub fn validate(&self) -> ModuleResult<()> {
        ensure_unique("menu", self.menus.seeds.iter().map(|menu| menu.id.clone()))?;
        ensure_unique(
            "job",
            self.jobs
                .entries
                .iter()
                .map(|job| job.definition.name.clone()),
        )?;
        ensure_unique(
            "resource",
            self.resources
                .resources
                .iter()
                .map(|resource| resource.id.clone()),
        )?;
        ensure_unique(
            "settings key",
            self.settings.keys.iter().map(|key| key.key.clone()),
        )?;
        self.settings
            .validate()
            .map_err(forge_kernel::module::ModuleError::Message)?;
        ensure_unique(
            "capability",
            self.capabilities.iter().flat_map(|batch| {
                batch
                    .entries()
                    .iter()
                    .map(|entry| entry.binding.descriptor().id.clone())
            }),
        )?;
        reject_intra_catalog_collisions("public", &self.public_routes.catalog)?;
        reject_intra_catalog_collisions("protected", &self.protected_routes.catalog)?;
        reject_intra_catalog_collisions("member", &self.member_routes.catalog)?;
        reject_route_family_collisions(
            "public",
            &self.public_routes.catalog,
            "protected",
            &self.protected_routes.catalog,
        )?;
        reject_route_family_collisions(
            "public",
            &self.public_routes.catalog,
            "member",
            &self.member_routes.catalog,
        )?;
        reject_route_family_collisions(
            "protected",
            &self.protected_routes.catalog,
            "member",
            &self.member_routes.catalog,
        )?;
        for pack in &self.shell_packs.packs {
            pack.validate()
                .map_err(forge_kernel::module::ModuleError::Message)?;
        }
        for scope in &self.admin_route_scopes.scopes {
            scope
                .validate()
                .map_err(forge_kernel::module::ModuleError::Message)?;
        }
        Ok(())
    }
}

fn catalog_norm_keys(catalog: &RouteCatalog) -> BTreeSet<String> {
    catalog
        .routes()
        .keys()
        .map(|key| match key.split_once(' ') {
            Some((method, path)) => format!("{method} {}", normalize_route_path(path)),
            None => key.clone(),
        })
        .collect()
}

fn reject_route_family_collisions(
    left_name: &str,
    left: &RouteCatalog,
    right_name: &str,
    right: &RouteCatalog,
) -> ModuleResult<()> {
    let overlap = catalog_norm_keys(left)
        .intersection(&catalog_norm_keys(right))
        .next()
        .cloned();
    if let Some(first) = overlap {
        return Err(forge_kernel::module::ModuleError::Message(format!(
            "route collision between {left_name} and {right_name}: {first}"
        )));
    }
    Ok(())
}

fn ensure_disjoint_route_catalogs(
    family: &str,
    left: &RouteCatalog,
    right: &RouteCatalog,
) -> ModuleResult<()> {
    let overlap = catalog_norm_keys(left)
        .intersection(&catalog_norm_keys(right))
        .next()
        .cloned();
    if let Some(first) = overlap {
        return Err(forge_kernel::module::ModuleError::Message(format!(
            "duplicate {family} route contribution: {first}"
        )));
    }
    if let Some(first) = left
        .named_routes()
        .keys()
        .find(|name| right.named_routes().contains_key(*name))
    {
        return Err(forge_kernel::module::ModuleError::Message(format!(
            "duplicate {family} named route: {first}"
        )));
    }
    Ok(())
}

fn reject_intra_catalog_collisions(family: &str, catalog: &RouteCatalog) -> ModuleResult<()> {
    let mut seen = BTreeSet::new();
    for key in catalog.routes().keys() {
        let normalized = match key.split_once(' ') {
            Some((method, path)) => format!("{method} {}", normalize_route_path(path)),
            None => key.clone(),
        };
        if !seen.insert(normalized.clone()) {
            return Err(forge_kernel::module::ModuleError::Message(format!(
                "ambiguous {family} route contribution: {normalized}"
            )));
        }
    }
    Ok(())
}

/// A Module that contributes the fixed aggregate.
pub trait ContributedModule: Module {
    fn contribute(&self) -> ModuleResult<ModuleContributions>;
}

fn merge_resources(
    target: &mut AdminResourceContribution,
    source: AdminResourceContribution,
) -> ModuleResult<()> {
    ensure_unique(
        "resource",
        target
            .resources
            .iter()
            .chain(source.resources.iter())
            .map(|resource| resource.id.clone()),
    )?;
    target.merge(source);
    Ok(())
}

fn merge_providers(
    target: &mut ResourceProviderContribution,
    source: ResourceProviderContribution,
) -> ModuleResult<()> {
    ensure_unique(
        "resource provider",
        target
            .providers
            .keys()
            .chain(source.providers.keys())
            .cloned(),
    )?;
    target.merge(source);
    Ok(())
}

fn merge_jobs(
    target: &mut JobHandlerContribution,
    source: JobHandlerContribution,
) -> ModuleResult<()> {
    ensure_unique(
        "job",
        target
            .entries
            .iter()
            .chain(source.entries.iter())
            .map(|entry| entry.definition.name.clone()),
    )?;
    target.merge(source);
    Ok(())
}

fn merge_settings(
    target: &mut SettingsKeyContribution,
    source: SettingsKeyContribution,
) -> ModuleResult<()> {
    ensure_unique(
        "settings key",
        target
            .keys
            .iter()
            .chain(source.keys.iter())
            .map(|key| key.key.clone()),
    )?;
    target.merge(source);
    Ok(())
}

fn merge_capabilities(
    target: &mut Vec<CapabilityContribution>,
    source: Vec<CapabilityContribution>,
) -> ModuleResult<()> {
    ensure_unique(
        "capability",
        target.iter().chain(source.iter()).flat_map(|batch| {
            batch
                .entries()
                .iter()
                .map(|entry| entry.binding.descriptor().id.clone())
        }),
    )?;
    target.extend(source);
    Ok(())
}

fn merge_application_surfaces(
    target: &mut ApplicationSurfaceContribution,
    source: ApplicationSurfaceContribution,
) -> ModuleResult<()> {
    ensure_unique(
        "application surface",
        target
            .surfaces
            .iter()
            .chain(source.surfaces.iter())
            .map(|(owner, _)| owner.clone()),
    )?;
    target.surfaces.extend(source.surfaces);
    Ok(())
}

fn merge_shell_packs(
    target: &mut ShellPackContribution,
    source: ShellPackContribution,
) -> ModuleResult<()> {
    for pack in &source.packs {
        pack.validate()
            .map_err(forge_kernel::module::ModuleError::Message)?;
    }
    ensure_unique(
        "shell pack",
        target
            .packs
            .iter()
            .chain(source.packs.iter())
            .map(|pack| pack.id.clone()),
    )?;
    target.packs.extend(source.packs);
    Ok(())
}

fn merge_admin_route_scopes(
    target: &mut AdminRouteScopeContribution,
    source: AdminRouteScopeContribution,
) -> ModuleResult<()> {
    for scope in &source.scopes {
        scope
            .validate()
            .map_err(forge_kernel::module::ModuleError::Message)?;
    }
    ensure_unique(
        "admin route prefix",
        target
            .scopes
            .iter()
            .chain(source.scopes.iter())
            .flat_map(|scope| scope.prefixes.iter().cloned()),
    )?;
    target.scopes.extend(source.scopes);
    Ok(())
}

fn ensure_unique(kind: &'static str, values: impl IntoIterator<Item = String>) -> ModuleResult<()> {
    let mut seen = BTreeSet::new();
    for value in values {
        if !seen.insert(value.clone()) {
            return Err(forge_kernel::module::ModuleError::Message(format!(
                "duplicate {kind}: {value}"
            )));
        }
    }
    Ok(())
}
