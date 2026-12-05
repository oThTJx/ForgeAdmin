//! AdminRuntime construction from Contribution specs + providers.

use crate::config::TenantMode;
use forge_admin_runtime::{
    project_admin, AdminProjection, AdminResourceSpec, AdminRuntime, AdminUnitOfWork, AuditSink,
    PermissionPolicy, ProjectAdminOutput, ResourceDataProvider,
};
use forge_compose::CapabilityCatalog;
use forge_events::{OutboxAppenderAdapter, PgOutboxStore};
use std::collections::HashMap;
use std::sync::Arc;

/// Merge capability Admin projections with legacy resource specs (legacy wins).
pub fn merge_admin_projections(
    catalog: &CapabilityCatalog,
    projections: &[AdminProjection],
    legacy: &[AdminResourceSpec],
) -> Result<ProjectAdminOutput, forge_admin_runtime::ProjectionError> {
    project_admin(catalog, projections, legacy)
}

pub fn build_runtime(
    audit: Arc<dyn AuditSink>,
    uow: Arc<dyn AdminUnitOfWork>,
    outbox: Arc<OutboxAppenderAdapter<PgOutboxStore>>,
    resources: Vec<AdminResourceSpec>,
    mut providers: HashMap<String, Arc<dyn ResourceDataProvider>>,
    tenant_mode: TenantMode,
) -> Result<AdminRuntime<PermissionPolicy>, String> {
    let mut policy = PermissionPolicy::new().scope_by_dept("dept_id");
    if tenant_mode == TenantMode::Required {
        policy = policy.enforce_tenant("tenant_id");
    }
    let mut admin_rt = AdminRuntime::new(policy)
        .with_audit(audit)
        .with_transaction_factory(uow)
        .with_outbox(outbox)
        .map_err(|e| e.to_string())?;

    for def in resources {
        if let Some(provider) = providers.remove(&def.id) {
            admin_rt
                .register(def, provider)
                .map_err(|e| format!("register resource: {e}"))?;
        } else {
            admin_rt
                .register_audit_resource(def)
                .map_err(|e| format!("register audit resource: {e}"))?;
        }
    }
    Ok(admin_rt)
}
