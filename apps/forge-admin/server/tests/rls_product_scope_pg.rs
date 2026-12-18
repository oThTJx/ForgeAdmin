//! Live PostgreSQL RLS verification for TenantProduct scoping.
//!
//! Runs when `FORGE_TEST_DATABASE_URL` (or `FORGE_DATABASE_URL`) points at a
//! role allowed to CREATE DATABASE/ROLE; soft-skips otherwise.

use forge_admin_server::database;
use forge_data_postgres::PgDatabase;
use forge_kernel::core::{
    with_tenant, with_tenant_product, TenantContext, TenantId, TenantProductScope,
};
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
    match url.rfind('/') {
        Some(index) => format!("{}/{}", &url[..index], database),
        None => url.to_string(),
    }
}

fn with_credentials(url: &str, user: &str, password: &str) -> String {
    let Some(scheme) = url.find("://") else {
        return url.to_string();
    };
    let rest = &url[scheme + 3..];
    let Some(at) = rest.find('@') else {
        return url.to_string();
    };
    format!(
        "{}{}:{}@{}",
        &url[..scheme + 3],
        user,
        password,
        &rest[at + 1..]
    )
}

fn time_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn tenant_scope(tenant: &str, product: &str) -> TenantProductScope {
    TenantProductScope {
        tenant_id: TenantId::new(tenant).expect("tenant id"),
        tenant_product_id: product.to_string(),
    }
}

#[tokio::test]
async fn tenant_product_rls_isolates_business_data_and_config_scopes() {
    let Some(url) = base_url() else {
        eprintln!("skipping: no test database url");
        return;
    };
    let admin = PgPool::connect(&with_database(&url, "postgres"))
        .await
        .expect("connect admin database");
    let suffix = format!("{}_{}", std::process::id(), time_nanos());
    let database = format!("forge_rls_scope_{suffix}");
    let role = format!("forge_rls_role_{suffix}");
    let password = "forge-rls-test-pass1";

    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE DATABASE \"{database}\""
    )))
    .execute(&admin)
    .await
    .expect("create database");

    let db_url = with_database(&url, &database);
    let db = PgDatabase::connect(&db_url)
        .await
        .expect("connect fresh database");
    database::apply(&db, database::all_module_fragments())
        .await
        .expect("migrations");
    database::rls::verify(&db).await.expect("rls verify");

    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE \"{role}\" LOGIN PASSWORD '{password}' NOSUPERUSER NOBYPASSRLS"
    )))
    .execute(&admin)
    .await
    .expect("create limited role");
    for statement in [
        format!("GRANT USAGE ON SCHEMA public TO \"{role}\""),
        format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO \"{role}\""
        ),
        format!("GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO \"{role}\""),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(db.pool())
            .await
            .expect("grant role privileges");
    }

    let limited = PgDatabase::connect(&with_credentials(&db_url, &role, password))
        .await
        .expect("connect limited role");

    // Instance rows are global metadata for this test; seed via platform pool.
    with_tenant(TenantContext::Global, async {
        for (id, tenant, product) in [
            ("t1:p1", "t1", "p1"),
            ("t1:p2", "t1", "p2"),
            ("t2:p1", "t2", "p1"),
        ] {
            sqlx::query(
                "INSERT INTO forge_tenant_product_instances
                    (id, tenant_id, product_id, status, assigned_at_unix_ms, updated_at_unix_ms)
                 VALUES ($1,$2,$3,'active',1,1)",
            )
            .bind(id)
            .bind(tenant)
            .bind(product)
            .execute(limited.pool())
            .await
            .expect("insert instance");
        }
    })
    .await;

    let catalog: forge_module_system::SharedCatalog = std::sync::Arc::new(
        forge_module_system::PgCatalog::new(limited.clone()),
    );
    let product_resolver = forge_admin_server::wiring::tenant_product::shared(catalog);
    let resolved = product_resolver
        .resolve("t1:p1")
        .await
        .expect("resolve active instance")
        .expect("active instance scope");
    assert_eq!(resolved.tenant_id.as_str(), "t1");
    assert_eq!(resolved.tenant_product_id, "t1:p1");
    assert!(product_resolver
        .resolve("t9:missing")
        .await
        .expect("resolve missing")
        .is_none());

    // Product business data: GUC default fills tenant_product_id; cross-product,
    // cross-tenant, tenant-only and platform reads fail closed.
    let t1 = TenantId::new("t1").expect("t1");
    with_tenant(
        TenantContext::Tenant(t1.clone()),
        with_tenant_product(tenant_scope("t1", "t1:p1"), async {
            sqlx::query(
                "INSERT INTO forge_ai_invocation
                    (invocation_id, request_id, route, operation, control_plane_version,
                     route_version, status, tenant_id)
                 VALUES ('inv-p1','req-p1','r','chat',1,1,'ok','t1')",
            )
            .execute(limited.pool())
            .await
            .expect("insert product invocation");
            let product_id: String = sqlx::query_scalar(
                "SELECT tenant_product_id FROM forge_ai_invocation WHERE invocation_id='inv-p1'",
            )
            .fetch_one(limited.pool())
            .await
            .expect("select own product invocation");
            assert_eq!(product_id, "t1:p1");
        }),
    )
    .await;

    with_tenant(
        TenantContext::Tenant(t1.clone()),
        with_tenant_product(tenant_scope("t1", "t1:p2"), async {
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::bigint FROM forge_ai_invocation WHERE invocation_id='inv-p1'",
            )
            .fetch_one(limited.pool())
            .await
            .expect("p2 count");
            assert_eq!(count, 0, "product P2 must not see P1 data");
        }),
    )
    .await;

    with_tenant(TenantContext::Tenant(t1.clone()), async {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM forge_ai_invocation WHERE invocation_id='inv-p1'",
        )
        .fetch_one(limited.pool())
        .await
        .expect("tenant-only count");
        assert_eq!(count, 0, "tenant-only context cannot read product data");
        let insert = sqlx::query(
            "INSERT INTO forge_ai_invocation
                (invocation_id, request_id, route, operation, control_plane_version,
                 route_version, status, tenant_id)
             VALUES ('inv-no-product','req-no','r','chat',1,1,'ok','t1')",
        )
        .execute(limited.pool())
        .await;
        assert!(insert.is_err(), "missing product context must fail closed");
    })
    .await;

    with_tenant(TenantContext::Global, async {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM forge_ai_invocation WHERE invocation_id='inv-p1'",
        )
        .fetch_one(limited.pool())
        .await
        .expect("platform count");
        assert_eq!(count, 0, "platform pool must not read product data");
    })
    .await;

    let t2 = TenantId::new("t2").expect("t2");
    with_tenant(
        TenantContext::Tenant(t2),
        with_tenant_product(tenant_scope("t2", "t2:p1"), async {
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::bigint FROM forge_ai_invocation WHERE invocation_id='inv-p1'",
            )
            .fetch_one(limited.pool())
            .await
            .expect("cross-tenant count");
            assert_eq!(count, 0, "another tenant must not see P1 data");
        }),
    )
    .await;

    // Settings three explicit scopes: deployment / tenant / tenant_product.
    with_tenant(TenantContext::Global, async {
        sqlx::query(
            "INSERT INTO forge_settings
                (id, scope, tenant_id, tenant_product_id, key, value, updated_at_unix_ms)
             VALUES ('set-deploy','deployment',NULL,NULL,'ui.scope','\"deploy\"',1)",
        )
        .execute(limited.pool())
        .await
        .expect("insert deployment setting");
    })
    .await;
    with_tenant(TenantContext::Tenant(t1.clone()), async {
        sqlx::query(
            "INSERT INTO forge_settings
                (id, scope, tenant_id, tenant_product_id, key, value, updated_at_unix_ms)
             VALUES ('set-tenant','tenant','t1',NULL,'ui.scope','\"tenant\"',1)",
        )
        .execute(limited.pool())
        .await
        .expect("insert tenant setting");
    })
    .await;
    with_tenant(
        TenantContext::Tenant(t1.clone()),
        with_tenant_product(tenant_scope("t1", "t1:p1"), async {
            sqlx::query(
                "INSERT INTO forge_settings
                    (id, scope, tenant_id, tenant_product_id, key, value, updated_at_unix_ms)
                 VALUES ('set-product','tenant_product','t1','t1:p1','ui.scope','\"product\"',1)",
            )
            .execute(limited.pool())
            .await
            .expect("insert product setting");
            let rows: Vec<(String,)> =
                sqlx::query_as("SELECT id FROM forge_settings WHERE key='ui.scope' ORDER BY id")
                    .fetch_all(limited.pool())
                    .await
                    .expect("product settings");
            assert_eq!(rows, vec![("set-product".to_string(),)]);
        }),
    )
    .await;
    with_tenant(TenantContext::Tenant(t1.clone()), async {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM forge_settings WHERE key='ui.scope' ORDER BY id")
                .fetch_all(limited.pool())
                .await
                .expect("tenant settings");
        assert_eq!(rows, vec![("set-tenant".to_string(),)]);
    })
    .await;
    with_tenant(TenantContext::Global, async {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM forge_settings WHERE key='ui.scope' ORDER BY id")
                .fetch_all(limited.pool())
                .await
                .expect("deployment settings");
        assert_eq!(rows, vec![("set-deploy".to_string(),)]);
    })
    .await;

    drop(limited);
    drop(db);
    let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)"
    )))
    .execute(&admin)
    .await;
    let _ = sqlx::query(sqlx::AssertSqlSafe(format!("DROP ROLE IF EXISTS \"{role}\"")))
        .execute(&admin)
        .await;
}
