//! First-class AI gateway Module (`forge.module.ai`).
//!
//! Persistence/stores live alongside Contributions; Admin HTTP lands in Task 17.

#![forbid(unsafe_code)]

mod catalog;
mod schema;
mod seed;
#[cfg(feature = "postgres")]
mod store;

pub use catalog::{
    credential_is_admin_resource, menu_seeds, permission_codes, resource_definitions,
    MENU_COMPONENT_KEYS,
};

/// Host fixture alias (matches other modules' `contributed_menu_seeds`).
pub fn contributed_menu_seeds() -> Vec<forge_admin_runtime::MenuSeed> {
    menu_seeds()
}
pub use schema::{migration_fragments, schema_mentions_legacy_policy, SCHEMA_SQL};
pub use seed::{AiBootstrapSeed, SeedPrompt, SeedRateLimitPolicy, SeedReport};

#[cfg(feature = "postgres")]
pub use seed::apply_if_control_plane_empty;
#[cfg(feature = "postgres")]
pub use store::{ControlPlaneStore, PgBudgetLedger, PgInvocationSink, PgMediaJobSink};

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_admin_runtime::{
    AdminResourceContribution, MenuContribution, MigrationContribution, PermissionContribution,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};

pub const MODULE_ID: &str = "forge.module.ai";

/// Lifecycle / Contribution owner. Host mounts HTTP in Task 17.
pub struct AiModule;

impl AiModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("ai.model_gateway")
            .requires("platform.secrets")
    }
}

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    AiModule::catalog_descriptor()
}

pub fn build() -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(AiModule))
}

pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    (module_id == MODULE_ID).then(catalog_descriptor)
}

impl Module for AiModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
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

impl ContributedModule for AiModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            resources: AdminResourceContribution::from_resources(resource_definitions()),
            ..ModuleContributions::default()
        })
    }
}
