//! W7-4b: the export archive can read a tenant's entitlement snapshots.

#![cfg(feature = "postgres")]

use forge_module_system::entitlement::{EntitlementSnapshot, EntitlementStatus};
use forge_module_system::tenant_lifecycle::build_archive;
use forge_module_system::{PgCatalog, TenantProductInstance, TenantProductStatus, TenantStore};

fn test_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => None,
    }
}

#[tokio::test]
async fn a_tenant_archive_carries_its_entitlement_snapshots() {
    let Some(url) = test_pg_url() else {
        return;
    };
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS forge_tenant_product_instances (
             id text PRIMARY KEY,
             tenant_id text NOT NULL,
             product_id text NOT NULL,
             status text NOT NULL DEFAULT 'active'
         );",
    )
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS forge_tenant_entitlements (
             tenant_id text NOT NULL,
             tenant_product_id text PRIMARY KEY,
             features jsonb NOT NULL DEFAULT '[]'::jsonb,
             quotas jsonb NOT NULL DEFAULT '{}'::jsonb,
             trial_ends_at_unix bigint,
             status text NOT NULL DEFAULT 'active',
             updated_at_unix bigint NOT NULL DEFAULT 0
         );",
    )
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::raw_sql("TRUNCATE forge_tenant_product_instances, forge_tenant_entitlements")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO forge_tenant_product_instances (id, tenant_id, product_id, status)
         VALUES ('t1:mall','t1','mall','active'), ('t2:mall','t2','mall','active')",
    )
    .execute(db.pool())
    .await
    .unwrap();
    let catalog = PgCatalog::new(db.clone());
    catalog
        .save_entitlement(&EntitlementSnapshot {
            tenant_product_id: "t1:mall".into(),
            features: ["mall.orders".to_string()].into_iter().collect(),
            quotas: [("orders".to_string(), 100u64)].into_iter().collect(),
            trial_ends_at_unix: None,
            status: EntitlementStatus::Active,
        })
        .await
        .unwrap();
    catalog
        .save_entitlement(&EntitlementSnapshot {
            tenant_product_id: "t2:mall".into(),
            features: Default::default(),
            quotas: Default::default(),
            trial_ends_at_unix: Some(9_999),
            status: EntitlementStatus::Trial,
        })
        .await
        .unwrap();

    let snapshots = catalog
        .list_entitlements_for_tenant("t1".into())
        .await
        .unwrap();
    assert_eq!(snapshots.len(), 1, "only t1's instance belongs to t1");
    assert_eq!(snapshots[0].tenant_product_id, "t1:mall");
    assert!(snapshots[0].features.contains("mall.orders"));
    assert_eq!(snapshots[0].status, EntitlementStatus::Active);

    let instances = vec![TenantProductInstance {
        id: "t1:mall".into(),
        tenant_id: "t1".into(),
        product_id: "mall".into(),
        status: TenantProductStatus::Active,
        assigned_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    }];
    let archive = build_archive("t1".into(), Vec::new(), instances, Vec::new(), snapshots);
    assert_eq!(archive.entitlements.len(), 1);
    assert_eq!(archive.entitlements[0].tenant_product_id, "t1:mall");
}
