//! W8-1: platform analytics reads projections only; archive has a retention gate.

use forge_module_system::read_model::{
    archive_plan, plan_reads, project_tenants, ReadConsumer, ReadModelError,
};

#[test]
fn platform_analytics_never_touches_business_tables() {
    let plan = plan_reads(ReadConsumer::PlatformAnalytics, true).unwrap();
    assert!(plan
        .tables
        .iter()
        .all(|table| table.starts_with("forge_read_model")));
    assert!(!plan
        .tables
        .iter()
        .any(|table| table.contains("forge_tenants")));

    // Without the projection the platform read fails closed instead of falling
    // back to tenant tables.
    assert_eq!(
        plan_reads(ReadConsumer::PlatformAnalytics, false),
        Err(ReadModelError::ProjectionMissing)
    );
}

#[test]
fn tenant_reads_keep_using_business_tables() {
    let tenant = plan_reads(ReadConsumer::TenantProduct, true).unwrap();
    assert!(tenant.tables.contains(&"forge_tenants"));
    assert!(!tenant
        .tables
        .iter()
        .any(|table| table.starts_with("forge_read_model")));

    // Projection availability does not change tenant reads.
    assert_eq!(
        plan_reads(ReadConsumer::TenantProduct, false)
            .unwrap()
            .tables,
        tenant.tables
    );
}

#[test]
fn archive_respects_retention_and_requires_a_copy_first() {
    let plan = archive_plan("forge_audit", 100 * 86_400, 30).unwrap();
    assert_eq!(plan.hot_table, "forge_audit");
    assert_eq!(plan.archive_table, "forge_audit_archive");
    assert_eq!(plan.cutoff_unix, 70 * 86_400);
    // Deletion is only allowed after the rows exist in the archive.
    assert!(!plan.may_delete_hot(0));
    assert!(plan.may_delete_hot(1));
    assert_eq!(
        archive_plan("forge_audit", 0, 0),
        Err(ReadModelError::InvalidRetention)
    );
}

#[test]
fn projection_rows_aggregate_counts_without_business_rows() {
    let tenant = forge_module_system::TenantRecord {
        id: "acme".into(),
        name: "Acme".into(),
        status: forge_module_system::TenantStatus::Suspended,
        description: Some("internal note".into()),
        created_at: 0,
        updated_at: 0,
    };
    let counts = std::collections::BTreeMap::from([("acme".to_string(), 4u64)]);
    let rows = project_tenants(&[tenant], &counts, 500);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, "suspended");
    assert_eq!(rows[0].members, 4);
    assert_eq!(rows[0].updated_at_unix, 500);
    let serialized = serde_json::to_string(&rows[0]).unwrap();
    assert!(
        !serialized.contains("internal note"),
        "free-text description must not leak into the projection"
    );
}
