//! Settings module (Platform): one typed settings surface for the product.
//!
//! Owns `forge_settings` (deployment/tenant scoped rows), the typed key
//! registry contributed through `SettingsKeyContribution`, override
//! resolution, audited writes, the DB-backed revision counter and the Admin
//! `/admin/settings` route.
//!
//! TODO(MT2-cutover, blocked): the legacy `forge_params` surface is still
//! present because it is owned by `forge-module-system` + host seed/schema
//! files (forbidden in this change). Remaining to delete in the cutover:
//! `forge_params` table (host `database/schema_baseline.sql`), system
//! `ConfigStore::{list_params,save_param,delete_param}` + `ParamRecord`,
//! `/admin/params` routes and `system.param.*` codes/menu, the OpenAPI shard in
//! `apps/forge-admin/server/src/openapi/auth.rs`, seed rows in `seed.rs`, and
//! the web `system.params` page. `forge.module-settings` is now the single
//! settings surface for new keys.

pub mod service;
pub mod store;

mod keys;
mod routes;

pub use keys::settings_keys;
pub use routes::{protected_routes, SettingsHttpState};
pub use service::{
    now_ms, SettingsEntry, SettingsError, SettingsResult, SettingsService, SettingsValueSource,
};
pub use store::{ExecutorSettingsStore, MemorySettingsStore, SettingsRow, SettingsStore};

use forge_admin_runtime::{
    button_seed, i18n_map, MenuContribution, MenuSeed, MigrationContribution, MigrationFragment,
    PermissionContribution,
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
    "settings.deployment.write",
    "settings.tenant.write",
];

const SCHEMA_BASELINE: &str = include_str!("schema_baseline.sql");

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
            parent_id: Some("forge.app.platform".into()),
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
        menus.push(button_seed(
            "settings.general",
            "settings.deployment.write",
            "修改部署设置",
            "Write deployment settings",
            1,
            MODULE_ID,
        ));
        menus.push(button_seed(
            "settings.general",
            "settings.tenant.write",
            "修改租户设置",
            "Write tenant settings",
            2,
            MODULE_ID,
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
