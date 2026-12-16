//! Product surface markers for the member-network distribution module.

use std::sync::Arc;

use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_assembly::ContributedModule;
use forge_module_distribution::api::{SharedMemberDistribution, MODULE_ID};
use forge_module_distribution::{
    DistributionModule, MemoryMemberDistribution, COMPONENT_KEY, JOB_ACCRUE_ORDER,
};

#[test]
fn menu_and_permission_markers() {
    let network = SharedMemberDistribution(Arc::new(MemoryMemberDistribution::new()));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let contrib = DistributionModule::new(network, audit, true, true, None)
        .contribute()
        .expect("contributions");

    assert_eq!(
        contrib
            .menus
            .seeds
            .iter()
            .find(|m| m.id == "biz.distribution")
            .and_then(|m| m.component_key.as_deref()),
        Some(COMPONENT_KEY)
    );
    assert!(contrib
        .protected_routes
        .catalog
        .routes()
        .keys()
        .any(|k| k.contains("/admin/distribution/rule")));
    assert!(contrib
        .member_routes
        .catalog
        .routes()
        .keys()
        .any(|k| k.contains("/member/distribution")));
    assert!(contrib
        .jobs
        .entries
        .iter()
        .any(|j| j.definition.name == JOB_ACCRUE_ORDER));
}

#[test]
fn catalog_module_id_stable() {
    assert_eq!(MODULE_ID, "forge.module.distribution");
    assert_eq!(
        DistributionModule::catalog_descriptor().id.as_str(),
        MODULE_ID
    );
}

#[test]
fn schema_baseline_has_member_network_only() {
    let sql = include_str!("../src/migrations/0001_baseline.sql");
    assert!(sql.contains("distribution_commission"));
    assert!(sql.contains("distribution_member"));
    assert!(!sql.contains("distribution_accrual"));
}

#[test]
fn schema_has_levels_and_commission_kinds() {
    let sql = include_str!("../src/migrations/0001_baseline.sql");
    assert!(sql.contains("CREATE TABLE public.distribution_level"));
    assert!(sql.contains("level_manual boolean"));
    assert!(sql.contains("commission_mode text"));
    assert!(sql.contains("kind text DEFAULT 'order'"));
    assert!(sql.contains("NULLS NOT DISTINCT"));
}
