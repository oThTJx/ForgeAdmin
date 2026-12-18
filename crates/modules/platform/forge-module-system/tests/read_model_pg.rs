//! W8-1b: projection tables accept idempotent upserts and read back.

#![cfg(feature = "postgres")]

use forge_module_system::read_model::{project_products, ReadModelProduct, ReadModelTenant};
use forge_module_system::PgCatalog;

fn test_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => None,
    }
}

#[tokio::test]
async fn projection_upserts_are_idempotent_and_tenant_scoped() {
    let Some(url) = test_pg_url() else {
        return;
    };
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS forge_read_model_tenant (
             tenant_id text PRIMARY KEY,
             name text NOT NULL,
             status text NOT NULL,
             members bigint NOT NULL DEFAULT 0,
             updated_at_unix bigint NOT NULL DEFAULT 0
         );",
    )
    .execute(db.pool())
    .await
    .expect("create projection table");
    let catalog = PgCatalog::new(db.clone());

    let first = ReadModelTenant {
        tenant_id: "acme".into(),
        name: "Acme".into(),
        status: "active".into(),
        members: 2,
        updated_at_unix: 100,
    };
    catalog
        .upsert_read_model_tenant(first.clone())
        .await
        .unwrap();
    // Re-running the projection must not duplicate and must carry the newest row.
    catalog
        .upsert_read_model_tenant(first.clone())
        .await
        .unwrap();
    let mut newer = first.clone();
    newer.members = 3;
    newer.updated_at_unix = 200;
    catalog.upsert_read_model_tenant(newer).await.unwrap();

    let rows = catalog.read_model_tenants().await.unwrap();
    let acme: Vec<_> = rows.iter().filter(|r| r.tenant_id == "acme").collect();
    assert_eq!(acme.len(), 1, "projection must not duplicate rows");
    assert_eq!(acme[0].members, 3);
    assert_eq!(acme[0].updated_at_unix, 200);
}

#[tokio::test]
async fn product_projection_upserts_are_idempotent() {
    let Some(url) = test_pg_url() else {
        return;
    };
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS forge_read_model_product (
             id text PRIMARY KEY,
             tenant_id text NOT NULL,
             product_id text NOT NULL,
             status text NOT NULL,
             updated_at_unix bigint NOT NULL DEFAULT 0
         );",
    )
    .execute(db.pool())
    .await
    .expect("create product projection table");
    let catalog = PgCatalog::new(db.clone());

    let instance = forge_module_system::TenantProductInstance {
        id: "acme:mall".into(),
        tenant_id: "acme".into(),
        product_id: "mall".into(),
        status: forge_module_system::TenantProductStatus::Active,
        assigned_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    };
    let first = project_products(std::slice::from_ref(&instance), 100);
    assert_eq!(first.len(), 1);
    catalog
        .upsert_read_model_product(first[0].clone())
        .await
        .unwrap();
    let mut newer: ReadModelProduct = first[0].clone();
    newer.status = "disabled".into();
    newer.updated_at_unix = 200;
    catalog.upsert_read_model_product(newer).await.unwrap();

    let rows = catalog.read_model_products().await.unwrap();
    let row: Vec<_> = rows.iter().filter(|r| r.id == "acme:mall").collect();
    assert_eq!(row.len(), 1, "product projection must not duplicate rows");
    assert_eq!(row[0].status, "disabled");
    assert_eq!(row[0].updated_at_unix, 200);
}
