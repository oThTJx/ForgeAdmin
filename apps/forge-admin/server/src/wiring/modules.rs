//! Profile resolve → ModuleRegistration → typed contributions.

use crate::catalog;
use forge_admin_runtime::{
    AdminResourceContribution, AdminResourceSpec, MenuContribution, MenuSeed,
    MigrationContribution, MigrationFragment, PermissionContribution, ResourceDataProvider,
    ResourceProviderContribution,
};
use forge_jobs::JobHandlerContribution;
use forge_module_storage::StorageModule;
use forge_module_system::SystemModule;
use forge_module_task::TaskModule;
use forge_compose::{dump_profile, load_profile_file, preflight_seams, resolve_profile};
use forge_data::Executor;
use forge_data_postgres::PgDatabase;
use forge_kernel::di::ContainerBuilder;
use forge_kernel::module::{ModuleAppBuilder, ModuleRegistration};
use forge_web::{PublicRouterContribution, Router, RouterContribution};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub struct ModuleAssembly {
    /// Open registration: host binds remaining seams then `finish()`.
    pub registration: ModuleRegistration,
    pub menus: Vec<MenuSeed>,
    pub permission_codes: Vec<String>,
    pub public_routes: Router,
    pub protected_routes: Router,
    pub resources: Vec<AdminResourceSpec>,
    pub providers: HashMap<String, Arc<dyn ResourceDataProvider>>,
    pub migration_fragments: Vec<MigrationFragment>,
    pub migration_owners: Vec<String>,
    pub job_handlers: JobHandlerContribution,
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("..")
}

/// Resolve profile, register modules into a shared ContainerBuilder (Executor pre-bound).
pub async fn assemble(db: &PgDatabase) -> Result<ModuleAssembly, String> {
    let root = repo_root();
    let profile_path = root.join("apps/forge-admin/profile.toml");
    let bundles_dir = root.join("bundles");
    let profile = load_profile_file(&profile_path)
        .map_err(|e| format!("load profile {}: {e}", profile_path.display()))?;
    let resolved = resolve_profile(&profile, &bundles_dir)
        .map_err(|e| format!("resolve profile: {e}"))?;
    tracing::info!("{}", dump_profile(&resolved).trim_end());
    catalog::require_feature(&resolved)?;
    preflight_seams(&resolved, catalog::describe)
        .map_err(|e| format!("profile preflight: {e}"))?;

    let executor: Arc<dyn Executor> = Arc::new(db.clone());
    let mut services = ContainerBuilder::new();
    let exec_bind = executor.clone();
    services
        .bind::<dyn Executor>(move || Ok(exec_bind.clone()))
        .map_err(|e| format!("bind Executor: {e}"))?;

    let mut module_builder = ModuleAppBuilder::new().with_services(services);

    if catalog::enabled(&resolved, forge_module_system::MODULE_ID) {
        module_builder = module_builder.module(SystemModule);
    }
    if catalog::enabled(&resolved, forge_module_task::MODULE_ID) {
        module_builder = module_builder.module(TaskModule);
    }
    if catalog::enabled(&resolved, forge_module_storage::MODULE_ID) {
        module_builder = module_builder.module(StorageModule);
    }

    #[cfg(feature = "orders")]
    if catalog::enabled(&resolved, forge_module_orders::MODULE_ID) {
        module_builder =
            module_builder.module(forge_module_orders::OrdersModule::new(executor.clone()));
    }

    #[cfg(feature = "crm")]
    if catalog::enabled(&resolved, forge_module_crm::MODULE_ID) {
        module_builder = module_builder.module(forge_module_crm::CrmModule::new(executor.clone()));
    }

    let mut registration = module_builder
        .register()
        .map_err(|e| format!("assemble modules: {e}"))?;

    let menus = registration
        .contributions_mut()
        .take::<MenuContribution>()
        .unwrap_or_default()
        .seeds;
    let permission_codes = registration
        .contributions_mut()
        .take::<PermissionContribution>()
        .unwrap_or_default()
        .codes;
    let protected_routes = registration
        .contributions_mut()
        .take::<RouterContribution>()
        .unwrap_or_default()
        .router;
    let public_routes = registration
        .contributions_mut()
        .take::<PublicRouterContribution>()
        .unwrap_or_default()
        .router;
    let resources = registration
        .contributions_mut()
        .take::<AdminResourceContribution>()
        .unwrap_or_default()
        .resources;
    let providers = registration
        .contributions_mut()
        .take::<ResourceProviderContribution>()
        .unwrap_or_default()
        .providers;
    let migrations = registration
        .contributions_mut()
        .take::<MigrationContribution>()
        .unwrap_or_default();
    let job_handlers = registration
        .contributions_mut()
        .take::<JobHandlerContribution>()
        .unwrap_or_default();

    Ok(ModuleAssembly {
        registration,
        menus,
        permission_codes,
        public_routes,
        protected_routes,
        resources,
        providers,
        migration_fragments: migrations.fragments,
        migration_owners: migrations.owners,
        job_handlers,
    })
}
