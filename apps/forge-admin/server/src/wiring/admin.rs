//! AdminRuntime construction from Contribution specs + providers.

use forge_admin_runtime::{
    AdminResourceSpec, AdminRuntime, AdminUnitOfWork, AuditSink, PermissionPolicy,
    ResourceDataProvider,
};
use forge_events::{OutboxAppenderAdapter, PgOutboxStore};
use std::collections::HashMap;
use std::sync::Arc;

pub fn build_runtime(
    audit: Arc<dyn AuditSink>,
    uow: Arc<dyn AdminUnitOfWork>,
    outbox: Arc<OutboxAppenderAdapter<PgOutboxStore>>,
    resources: Vec<AdminResourceSpec>,
    mut providers: HashMap<String, Arc<dyn ResourceDataProvider>>,
) -> Result<AdminRuntime<PermissionPolicy>, String> {
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new().scope_by_dept("dept_id"))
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
