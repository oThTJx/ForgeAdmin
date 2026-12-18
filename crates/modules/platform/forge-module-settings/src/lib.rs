//! Settings module (Platform): one typed settings surface for the product.
//!
//! Owns `forge_settings` (deployment / tenant / tenant_product scoped rows), the typed key
//! registry contributed through `SettingsKeyContribution`, override
//! resolution, audited writes, the DB-backed revision counter and the Admin
//! `/admin/settings` route.
//!
//! `forge_params` / `/admin/params` were removed in the MT2 cutover; this module
//! is the only settings surface.

pub mod keys;
mod routes;
pub mod service;
pub mod store;

pub use keys::settings_keys;
pub use routes::{protected_routes, SettingsHttpState};
pub use service::{
    now_ms, SettingsContext, SettingsEntry, SettingsError, SettingsResult, SettingsService,
    SettingsValueSource,
};
pub use store::{ExecutorSettingsStore, MemorySettingsStore, SettingsRow, SettingsStore};

use forge_admin_runtime::{
    button_seed, i18n_map, MenuContribution, MenuSeed, MenuSurface, MigrationContribution,
    MigrationFragment, PermissionContribution,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::settings::SettingsKeyContribution;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleKind, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.settings";
pub const COMPONENT_KEY: &str = "settings.general";
pub const SETTINGS_PERMISSION_CODES: &[&str] = &[
    "settings.access",
    "settings.deployment.access",
    "settings.deployment.write",
    "settings.tenant.write",
    "settings.product.write",
];

const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        SCHEMA_BASELINE,
    )]
}

pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .module_kind(ModuleKind::Platform)
        .provides("settings")
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    SettingsModule::menu_seeds()
}

pub fn contributed_permission_codes() -> Vec<String> {
    SETTINGS_PERMISSION_CODES
        .iter()
        .map(|code| (*code).to_string())
        .collect()
}

/// Shared handle carried through host wiring (W3 reads deployment keys).
#[derive(Clone)]
pub struct SettingsServiceSlot(pub Arc<SettingsService>);

pub struct SettingsModule {
    service: Arc<SettingsService>,
}

impl SettingsModule {
    pub fn new(service: Arc<SettingsService>) -> Self {
        Self { service }
    }

    fn http_state(&self) -> SettingsHttpState {
        SettingsHttpState {
            service: Arc::clone(&self.service),
        }
    }

    fn menu_seeds() -> Vec<MenuSeed> {
        let mut menus = vec![MenuSeed {
            id: "settings.general".into(),
            surface: Some(MenuSurface::Base),
            parent_id: None,
            title: "系统设置".into(),
            title_i18n: i18n_map("系统设置", "Settings"),
            path: Some("/admin/settings".into()),
            component_key: Some(COMPONENT_KEY.into()),
            permission: Some("settings.access".into()),
            menu_type: "menu".into(),
            sort: 50,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:settings-4-line".into()),
            ..MenuSeed::default()
        }];
        menus.push(MenuSeed {
            id: "settings.deployment".into(),
            surface: Some(MenuSurface::Control),
            parent_id: None,
            title: "部署配置".into(),
            title_i18n: i18n_map("部署配置", "Deployment settings"),
            path: Some("/admin/settings/deployment".into()),
            component_key: Some("settings.deployment".into()),
            permission: Some("settings.deployment.access".into()),
            menu_type: "menu".into(),
            sort: 51,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:shield-keyhole-line".into()),
            ..MenuSeed::default()
        });
        menus.push(button_seed(
            "settings.deployment",
            "settings.deployment.write",
            "修改部署设置",
            "Write deployment settings",
            1,
            MODULE_ID,
            MenuSurface::Control,
        ));
        menus.push(button_seed(
            "settings.general",
            "settings.tenant.write",
            "修改租户设置",
            "Write tenant settings",
            1,
            MODULE_ID,
            MenuSurface::Base,
        ));
        menus.push(button_seed(
            "settings.general",
            "settings.product.write",
            "修改产品设置",
            "Write product settings",
            2,
            MODULE_ID,
            MenuSurface::Base,
        ));
        menus
    }
}

impl Module for SettingsModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for SettingsModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(Self::menu_seeds()),
            permissions: PermissionContribution::from_codes(
                SETTINGS_PERMISSION_CODES.iter().copied(),
            ),
            protected_routes: protected_routes(self.http_state()),
            settings: SettingsKeyContribution::from_keys(settings_keys()),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec!["/admin/settings".into()],
                }],
            },
            ..ModuleContributions::default()
        })
    }
}

/// Build the module over a service whose registry the host hydrates with all
/// contributed keys (this module's own keys are always present).
pub fn build(service: Arc<SettingsService>) -> ModuleResult<Arc<dyn ContributedModule>> {
    service
        .set_keys(settings_keys())
        .map_err(|error| forge_kernel::module::ModuleError::Message(error.to_string()))?;
    Ok(Arc::new(SettingsModule::new(service)))
}
