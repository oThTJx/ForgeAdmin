//! First-class AI assistant Module (`forge.module.assistant`).

#![forbid(unsafe_code)]

mod audit_adapter;
mod catalog;
mod config;
mod cost_lookup;
mod http;
mod jobs;
mod menus;
mod metrics_telemetry;
mod migrations;
mod recovery;
mod runtime;

pub use audit_adapter::AdminAssistantAuditAdapter;
pub use catalog::catalog_descriptor;
pub use forge_assistant::{
    AssistantAgentStore, AssistantMessage, AssistantRunEvent, AssistantRunEventKind,
    AssistantStoreError, AssistantThread, MemoryAssistantAgentStore, RunLease,
};
pub use http::{
    customer_routes, kb_routes, operator_routes, CustomerSessionSigner, KbGateway,
    PERMISSION_APPROVAL_REVIEW, PERMISSION_CHAT, PERMISSION_KB,
};
pub use jobs::{RetainTerminalJob, StoreRetainTerminalJob, RETENTION_JOB_NAME};
pub use metrics_telemetry::MetricsTelemetry;
pub use migrations::migration_fragments;
pub use recovery::{recover_assistant_tick, recover_stale_work, RecoveryReport};
pub use runtime::{
    AssistantRuntimeSlot, AssistantRuntimeState, AssistantStartupError, CustomerRuntimeState,
    OperatorRuntimeState,
};

/// Menu seeds for Host fixtures (include KB when `include_kb`).
pub fn contributed_menu_seeds(include_kb: bool) -> Vec<forge_admin_runtime::MenuSeed> {
    menus::menu_seeds(include_kb)
}

/// Permission codes contributed by this Module (Host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    menus::permission_codes(true)
}

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_admin_runtime::{MenuContribution, MigrationContribution, PermissionContribution};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_jobs::{JobDefinition, JobHandlerContribution};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};

/// Stable Module id.
pub const MODULE_ID: &str = "forge.module.assistant";

/// Lifecycle / Contribution owner.
pub struct AssistantModule {
    runtime: AssistantRuntimeSlot,
}

pub fn build(runtime: AssistantRuntimeSlot) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(AssistantModule { runtime }))
}

impl Module for AssistantModule {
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

impl ContributedModule for AssistantModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let include_kb = self.runtime.has_knowledge();
        let mut contrib = ModuleContributions {
            protected_routes: operator_routes(self.runtime.clone()),
            menus: MenuContribution::from_seeds(menus::menu_seeds(include_kb)),
            permissions: PermissionContribution::from_codes(menus::permission_codes(include_kb)),
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            jobs: JobHandlerContribution::single(
                JobDefinition::new(jobs::RETENTION_JOB_NAME).permission(PERMISSION_CHAT),
                Arc::new(jobs::RetainTerminalJob::new(self.runtime.clone())),
            ),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec!["/admin/assistant".into(), "/admin/kb".into()],
                }],
            },
            ..ModuleContributions::default()
        };
        if self.runtime.has_customer() {
            contrib.public_routes = customer_routes(self.runtime.clone());
        }
        if include_kb {
            contrib
                .protected_routes
                .merge(kb_routes(self.runtime.clone()));
        }
        Ok(contrib)
    }
}
