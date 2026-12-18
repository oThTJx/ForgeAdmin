//! W7-2/W7-3 SQL round-trips against a real PostgreSQL.
//!
//! Runs when `FORGE_TEST_DATABASE_URL` points at a disposable database.

#![cfg(feature = "postgres")]

use forge_module_system::entitlement::{EntitlementSnapshot, EntitlementStatus};
use forge_module_system::usage::UsageEvent;
use forge_module_system::PgCatalog;
use std::collections::{BTreeMap, BTreeSet};

fn test_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("FORGE_REQUIRE_PG_TESTS").is_err(),
                "FORGE_REQUIRE_PG_TESTS=1 but FORGE_TEST_DATABASE_URL is unset"
            );
            None
        }
    }
}

#[tokio::test]
async fn usage_events_are_idempotent_and_totals_aggregate() {
    let Some(url) = test_pg_url() else {
        return;
    };
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    let catalog = PgCatalog::new(db.clone());
    sqlx::raw_sql(
        "DROP TABLE IF EXISTS forge_usage_events, forge_usage_daily, forge_tenant_product_instances;
         CREATE TABLE forge_tenant_product_instances (
             id text PRIMARY KEY,
             tenant_id text NOT NULL,
             product_id text NOT NULL,
             status text NOT NULL DEFAULT 'active',
             assigned_at_unix_ms bigint NOT NULL DEFAULT 0,
             updated_at_unix_ms bigint NOT NULL DEFAULT 0
         );
         INSERT INTO forge_tenant_product_instances (id, tenant_id, product_id)
         VALUES ('acme:mall', 'acme', 'mall'), ('other:mall', 'other', 'mall');
         CREATE TABLE forge_usage_events (
             tenant_id text NOT NULL,
             tenant_product_id text NOT NULL,
             event_id text NOT NULL,
             metric text NOT NULL,
             amount bigint NOT NULL,
             occurred_at_unix bigint NOT NULL,
             PRIMARY KEY (tenant_product_id, event_id)
         );
         CREATE TABLE forge_usage_daily (
             tenant_id text NOT NULL,
             tenant_product_id text NOT NULL,
             metric text NOT NULL,
             day date NOT NULL,
             total bigint DEFAULT 0 NOT NULL,
             PRIMARY KEY (tenant_product_id, metric, day)
         );",
    )
    .execute(db.pool())
    .await
    .expect("create usage tables");

    let event = UsageEvent {
        id: "evt-1".into(),
        tenant_product_id: "acme:mall".into(),
        metric: "ai.tokens".into(),
        amount: 10,
        occurred_at_unix: 1_000,
    };
    assert!(catalog.record_usage(&event).await.unwrap());
    // Replay must not double count.
    assert!(!catalog.record_usage(&event).await.unwrap());
    assert_eq!(
        catalog.usage_total("acme:mall", "ai.tokens").await.unwrap(),
        10
    );
    assert_eq!(
        catalog
            .usage_total("other:mall", "ai.tokens")
            .await
            .unwrap(),
        0
    );

    use sqlx::Row;
    let row = sqlx::query("SELECT total FROM forge_usage_daily WHERE tenant_product_id = $1")
        .bind("acme:mall")
        .fetch_one(db.pool())
        .await
        .expect("daily row");
    assert_eq!(row.try_get::<i64, _>("total").unwrap(), 10);
}

#[tokio::test]
async fn entitlement_snapshot_roundtrips() {
    let Some(url) = test_pg_url() else {
        return;
    };
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    let catalog = PgCatalog::new(db.clone());
    sqlx::raw_sql(
        "DROP TABLE IF EXISTS forge_tenant_entitlements, forge_tenant_product_instances;
         CREATE TABLE forge_tenant_product_instances (
             id text PRIMARY KEY,
             tenant_id text NOT NULL,
             product_id text NOT NULL,
             status text NOT NULL DEFAULT 'active',
             assigned_at_unix_ms bigint NOT NULL DEFAULT 0,
             updated_at_unix_ms bigint NOT NULL DEFAULT 0
         );
         INSERT INTO forge_tenant_product_instances (id, tenant_id, product_id)
         VALUES ('acme:mall', 'acme', 'mall');
         CREATE TABLE forge_tenant_entitlements (
             tenant_id text NOT NULL,
             tenant_product_id text PRIMARY KEY,
             features jsonb DEFAULT '[]'::jsonb NOT NULL,
             quotas jsonb DEFAULT '{}'::jsonb NOT NULL,
             trial_ends_at_unix bigint,
             status text DEFAULT 'active'::text NOT NULL,
             updated_at_unix bigint DEFAULT 0 NOT NULL
         );",
    )
    .execute(db.pool())
    .await
    .expect("create entitlement table");

    assert!(catalog
        .entitlement_snapshot("acme:mall")
        .await
        .unwrap()
        .is_none());

    let snapshot = EntitlementSnapshot {
        tenant_product_id: "acme:mall".into(),
        features: BTreeSet::from(["orders".to_string()]),
        quotas: BTreeMap::from([("seats".to_string(), 10)]),
        trial_ends_at_unix: Some(2_000),
        status: EntitlementStatus::Trial,
    };
    catalog.save_entitlement(&snapshot).await.unwrap();
    assert_eq!(
        catalog.entitlement_snapshot("acme:mall").await.unwrap(),
        Some(snapshot)
    );
}
