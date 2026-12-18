//! TenantProduct scoping for the production integration-catalog consumer.
//!
//! `PgIntegrationCatalog::load_snapshot` is what the host composes for payment
//! and runtime consumption; the scoped admin store does not protect that path.
//! A product shell must not see a sibling product instance's applications.
//!
//! Runs when `FORGE_TEST_DATABASE_URL` (or `FORGE_DATABASE_URL`) points at a
//! role allowed to CREATE DATABASE; soft-skips otherwise, matching
//! `rls_product_scope_pg`.

use forge_admin_server::database;
use forge_data_postgres::PgDatabase;
use forge_kernel::core::{
    with_tenant, with_tenant_product, TenantContext, TenantId, TenantProductScope,
};
use forge_module_integrations::PgIntegrationCatalog;
use forge_module_integrations_api::IntegrationCatalog;
use sqlx::PgPool;

fn base_url() -> Option<String> {
    for key in ["FORGE_TEST_DATABASE_URL", "FORGE_DATABASE_URL"] {
        if let Ok(url) = std::env::var(key) {
            if !url.trim().is_empty() {
                return Some(url);
            }
        }
    }
    None
}

fn with_database(url: &str, database: &str) -> String {
    let (base, tail) = match url.find('?') {
        Some(index) => (&url[..index], &url[index..]),
        None => (url, ""),
    };
    match base.rfind('/') {
        Some(index) => format!("{}/{}{}", &base[..index], database, tail),
        None => format!("{database}{tail}"),
    }
}

fn time_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn scope(tenant: &str, product: &str) -> TenantProductScope {
    TenantProductScope {
        tenant_id: TenantId::new(tenant).expect("tenant id"),
        tenant_product_id: product.to_string(),
    }
}

#[tokio::test]
async fn product_snapshot_excludes_sibling_product_applications() {
    let Some(url) = base_url() else {
        eprintln!("skipping: no test database url");
        return;
    };
    let admin = PgPool::connect(&with_database(&url, "postgres"))
        .await
        .expect("connect admin database");
    let suffix = format!("{}_{}", std::process::id(), time_nanos());
    let database = format!("forge_icat_scope_{suffix}");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE DATABASE \"{database}\""
    )))
    .execute(&admin)
    .await
    .expect("create database");
    let db = PgDatabase::connect(&with_database(&url, &database))
        .await
        .expect("connect fresh database");
    database::apply(&db, database::all_module_fragments())
        .await
        .expect("migrations");

    for (connection, product) in [("conn_p1", "t1:p1"), ("conn_p2", "t1:p2")] {
        sqlx::query(
            "INSERT INTO forge_integration_connections
                (id, data_scope, tenant_id, tenant_product_id, provider_key, kind, enabled)
             VALUES ($1, 'tenant_product', 't1', $2, 'wechat', 'integration_application', TRUE)",
        )
        .bind(connection)
        .bind(product)
        .execute(db.pool())
        .await
        .expect("insert connection");
    }
    for (id, connection, product) in [
        ("app_p1", "conn_p1", "t1:p1"),
        ("app_p2", "conn_p2", "t1:p2"),
    ] {
        sqlx::query(
            "INSERT INTO integration_applications
                (id, data_scope, tenant_id, tenant_product_id, connection_id,
                 provider, app_type, app_id, display_name, enabled, config_version)
             VALUES ($1, 'tenant_product', 't1', $2, $3,
                 'wechat', 'wechat_mnp', $4, $4, TRUE, 1)",
        )
        .bind(id)
        .bind(product)
        .bind(connection)
        .bind(format!("wx_{id}"))
        .execute(db.pool())
        .await
        .expect("insert application");
    }

    // A tenant-level application/merchant for the same tenant: visible to a
    // tenant consumer, invisible to a product instance (and vice versa).
    sqlx::query(
        "INSERT INTO forge_integration_connections
            (id, data_scope, tenant_id, provider_key, kind, enabled)
         VALUES ('conn_tenant', 'tenant', 't1', 'wechat', 'integration_application', TRUE)",
    )
    .execute(db.pool())
    .await
    .expect("insert tenant connection");
    sqlx::query(
        "INSERT INTO integration_applications
            (id, data_scope, tenant_id, connection_id, provider, app_type,
             app_id, display_name, enabled, config_version)
         VALUES ('app_tenant', 'tenant', 't1', 'conn_tenant', 'wechat',
             'wechat_mnp', 'wx_app_tenant', 'wx_app_tenant', TRUE, 1)",
    )
    .execute(db.pool())
    .await
    .expect("insert tenant application");
    for (id, connection, product) in [
        ("merch_p1", "conn_p1", "t1:p1"),
        ("merch_tenant", "conn_tenant", ""),
    ] {
        let scope_product = if product.is_empty() {
            None
        } else {
            Some(product)
        };
        sqlx::query(
            "INSERT INTO integration_merchant_credentials
                (id, data_scope, tenant_id, tenant_product_id, connection_id,
                 provider, merchant_id, display_name, enabled, config_version)
             VALUES ($1::text,
                 CASE WHEN $3::text IS NULL THEN 'tenant' ELSE 'tenant_product' END,
                 't1', $3::text, $2, 'wechat', $1, $1, TRUE, 1)",
        )
        .bind(id)
        .bind(connection)
        .bind(scope_product)
        .execute(db.pool())
        .await
        .expect("insert merchant");
    }

    let catalog = PgIntegrationCatalog::new(db.clone());
    let product_scope = forge_module_integrations::IntegrationScope::TenantProduct {
        tenant_id: "t1".into(),
        tenant_product_id: "t1:p1".into(),
    };
    let snapshot = with_tenant_product(scope("t1", "t1:p1"), catalog.load_snapshot(product_scope))
        .await
        .expect("load snapshot under product scope");

    let ids: Vec<&str> = snapshot
        .applications
        .iter()
        .map(|application| application.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["app_p1"],
        "a product shell must not see a sibling product instance's applications"
    );
    let merchants: Vec<&str> = snapshot
        .merchants
        .iter()
        .map(|merchant| merchant.id.as_str())
        .collect();
    assert_eq!(
        merchants,
        vec!["merch_p1"],
        "a product snapshot must scope merchants to the same instance"
    );

    let tenant_scope = forge_module_integrations::IntegrationScope::Tenant {
        tenant_id: "t1".into(),
    };
    let tenant_snapshot = with_tenant(
        TenantContext::Tenant(TenantId::new("t1").unwrap()),
        catalog.load_snapshot(tenant_scope),
    )
    .await
    .expect("load snapshot under tenant scope");
    let tenant_applications: Vec<&str> = tenant_snapshot
        .applications
        .iter()
        .map(|application| application.id.as_str())
        .collect();
    assert_eq!(
        tenant_applications,
        vec!["app_tenant"],
        "a tenant consumer keeps its tenant-scoped application and sees no product rows"
    );
    let tenant_merchants: Vec<&str> = tenant_snapshot
        .merchants
        .iter()
        .map(|merchant| merchant.id.as_str())
        .collect();
    assert_eq!(
        tenant_merchants,
        vec!["merch_tenant"],
        "a tenant consumer keeps its tenant-scoped merchant and sees no product rows"
    );

    let drop_database = format!("DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)");
    let _ = sqlx::query(sqlx::AssertSqlSafe(drop_database))
        .execute(&admin)
        .await;
}
