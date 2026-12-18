//! First-class AI gateway Module (`forge.module.ai`).

#![forbid(unsafe_code)]

mod admin_plane;
mod catalog;
mod connection_scope;
mod day;
mod jobs;
mod noop_gateway;
mod overview;
mod routes;
mod schema;
mod seed;
#[cfg(feature = "postgres")]
mod store;
mod tenant_policy;

pub use overview::{AiOverviewResponse, CostWindow, CostWindows};

pub use admin_plane::{
    AdminPlane, AdminPlaneOptions, CredentialView, PromptAdminRecord, PromptVersionView,
};
pub use catalog::{credential_is_admin_resource, resource_definitions, MENU_COMPONENT_KEYS};
pub use connection_scope::ConnectionScope;
pub use jobs::{usage_rollup_definition, USAGE_ROLLUP_JOB};
pub use noop_gateway::NoopAiGateway;
pub use routes::{
    build_http_state, owned_admin_paths, protected_routes, AiHttpState, AiModuleBuildInput,
    SharedAdminPlane, SharedAiGateway,
};
pub use schema::{migration_fragments, SCHEMA_SQL};
pub use seed::{AiBootstrapSeed, SeedPrompt, SeedRateLimitPolicy, SeedReport};

#[cfg(feature = "postgres")]
pub use seed::apply_if_control_plane_empty;
#[cfg(feature = "postgres")]
pub use store::{ControlPlaneStore, PgBudgetLedger, PgInvocationSink, PgMediaJobSink};

/// Host fixture alias (matches other modules' `contributed_menu_seeds`).
pub fn contributed_menu_seeds() -> Vec<forge_admin_runtime::MenuSeed> {
    catalog::menu_seeds()
}

/// Permission codes contributed by this Module (Host fixtures / tests).
pub fn contributed_permission_codes() -> Vec<&'static str> {
    catalog::permission_codes()
}

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_admin_runtime::{
    AdminResourceContribution, MenuContribution, MigrationContribution, PermissionContribution,
};
use forge_assembly::{ContributedModule, ModuleContributions};
#[cfg(feature = "postgres")]
use forge_jobs::JobHandlerContribution;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};

pub use forge_module_ai_api::MODULE_ID;

/// Lifecycle / Contribution owner.
pub struct AiModule {
    http: AiHttpState,
    #[cfg(feature = "postgres")]
    store: Option<store::ControlPlaneStore>,
}

impl AiModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .module_kind(forge_kernel::module::ModuleKind::Hosted)
            .hosted_by(["forge.module.system", "forge.module.mall"])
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

pub fn build(input: AiModuleBuildInput) -> ModuleResult<Arc<dyn ContributedModule>> {
    #[cfg(feature = "postgres")]
    let store = input.store.clone();
    let http = build_http_state(input)
        .map_err(|e| forge_kernel::module::ModuleError::Message(e.message().to_string()))?;
    Ok(Arc::new(AiModule {
        http,
        #[cfg(feature = "postgres")]
        store,
    }))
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
        #[cfg_attr(not(feature = "postgres"), allow(unused_mut))]
        let mut contrib = ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(catalog::menu_seeds()),
            permissions: PermissionContribution::from_codes(catalog::permission_codes()),
            resources: AdminResourceContribution::from_resources(resource_definitions()),
            protected_routes: protected_routes(self.http.clone()),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec![
                        "/admin/ai".into(),
                        "/admin/ai_connection".into(),
                        "/admin/ai_model".into(),
                        "/admin/ai_route".into(),
                        "/admin/ai_rate_limit_policy".into(),
                        "/admin/ai_budget_policy".into(),
                        "/admin/ai_prompt".into(),
                        "/admin/ai_invocation".into(),
                        "/admin/ai_usage".into(),
                    ],
                }],
            },
            ..ModuleContributions::default()
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = self.store.clone() {
            contrib.jobs = JobHandlerContribution::single(
                jobs::usage_rollup_definition(),
                Arc::new(jobs::UsageRollupJob::new(store)),
            );
        }
        Ok(contrib)
    }
}
