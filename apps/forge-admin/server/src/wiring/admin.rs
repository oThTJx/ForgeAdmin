//! AdminRuntime construction from Contribution specs + providers.

use crate::config::{tenant_resource_unscoped_allowed, TenantMode};
use forge_admin_runtime::{
    project_admin, AdminProjection, AdminResourceSpec, AdminRuntime, AdminUnitOfWork, AuditSink,
    PermissionPolicy, ProjectAdminOutput, ResourceDataProvider,
};
use forge_compose::CapabilityCatalog;
use forge_events::{OutboxAppenderAdapter, PgOutboxStore};
use std::collections::HashMap;
use std::sync::Arc;

/// Merge capability Admin projections with directly registered resource specs (direct specs win).
pub fn merge_admin_projections(
    catalog: &CapabilityCatalog,
    projections: &[AdminProjection],
    existing: &[AdminResourceSpec],
) -> Result<ProjectAdminOutput, forge_admin_runtime::ProjectionError> {
    project_admin(catalog, projections, existing)
}

pub fn build_runtime(
    audit: Arc<dyn AuditSink>,
    uow: Arc<dyn AdminUnitOfWork>,
    outbox: Arc<OutboxAppenderAdapter<PgOutboxStore>>,
    resources: Vec<AdminResourceSpec>,
    mut providers: HashMap<String, Arc<dyn ResourceDataProvider>>,
    tenant_mode: TenantMode,
    tenant_unscoped_allow: &[String],
) -> Result<AdminRuntime<PermissionPolicy>, String> {
    let mut policy = PermissionPolicy::new().scope_by_dept("dept_id");
    if tenant_mode == TenantMode::Required {
        policy = policy
            .enforce_tenant_id()
            .tenant_unscoped(tenant_unscoped_allow.iter().cloned());
        preflight_tenant_fields(
            &resources,
            forge_kernel::core::TENANT_ID_FIELD,
            tenant_unscoped_allow,
        )?;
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

/// When `FORGE_TENANT_MODE=required`, every CRUD-backed resource must declare
/// `tenant_id` **or** appear on `FORGE_TENANT_UNSCOPED_ALLOW` (exact id or
/// trailing-dot prefix). Allowlisted resources log a boot warning.
pub fn preflight_tenant_fields(
    resources: &[AdminResourceSpec],
    field: &str,
    allowlist: &[String],
) -> Result<(), String> {
    let mut missing = Vec::new();
    for spec in resources {
        // Audit-only / meta specs without a provider still participate in the
        // contribution list; allowlist covers core prefixes by default.
        let has = spec.fields.iter().any(|f| f.key == field);
        if has {
            continue;
        }
        if tenant_resource_unscoped_allowed(&spec.id, allowlist) {
            tracing::warn!(
                resource = %spec.id,
                owner = %spec.owner_id,
                "FORGE_TENANT_MODE=required but resource is on FORGE_TENANT_UNSCOPED_ALLOW (single-tenant)"
            );
            continue;
        }
        missing.push(format!("{} ({})", spec.id, spec.owner_id));
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "FORGE_TENANT_MODE=required but these Admin resources lack field `{field}` \
         and are not listed in FORGE_TENANT_UNSCOPED_ALLOW: {}",
        missing.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_tenant_unscoped_allow;
    use forge_admin_runtime::AdminFieldSpec;

    fn spec(id: &str, with_tenant: bool) -> AdminResourceSpec {
        let mut s = AdminResourceSpec::new(id, "access");
        s.owner_id = "forge.module.test".into();
        if with_tenant {
            s = s.field(AdminFieldSpec::text("tenant_id"));
        }
        s.field(AdminFieldSpec::text("name"))
    }

    #[test]
    fn required_mode_rejects_unscoped_business_resource() {
        let allow = default_tenant_unscoped_allow();
        let err =
            preflight_tenant_fields(&[spec("orders", false)], "tenant_id", &allow).unwrap_err();
        assert!(err.contains("orders"), "{err}");
        assert!(err.contains("FORGE_TENANT_UNSCOPED_ALLOW"), "{err}");
    }

    #[test]
    fn allowlist_exact_id_passes_with_warning_path() {
        let mut allow = default_tenant_unscoped_allow();
        allow.push("customers".into());
        assert!(preflight_tenant_fields(&[spec("customers", false)], "tenant_id", &allow).is_ok());
    }

    #[test]
    fn builtin_prefix_allows_system_resources() {
        let allow = default_tenant_unscoped_allow();
        assert!(
            preflight_tenant_fields(&[spec("system.users", false)], "tenant_id", &allow).is_ok()
        );
    }

    #[test]
    fn builtin_ai_resource_ids_allow_handler_owned_isolation() {
        let allow = default_tenant_unscoped_allow();
        assert!(
            preflight_tenant_fields(&[spec("ai_connection", false)], "tenant_id", &allow).is_ok()
        );
        assert!(preflight_tenant_fields(&[spec("ai_route", false)], "tenant_id", &allow).is_ok());
        let err =
            preflight_tenant_fields(&[spec("ai_unknown", false)], "tenant_id", &allow).unwrap_err();
        assert!(err.contains("ai_unknown"), "{err}");
    }

    #[test]
    fn tenant_field_present_skips_allowlist() {
        let allow = Vec::new();
        assert!(preflight_tenant_fields(&[spec("orders", true)], "tenant_id", &allow).is_ok());
    }
}
