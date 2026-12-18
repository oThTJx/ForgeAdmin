//! W7-5b: SCIM rows persist per tenant and replay idempotently.

#![cfg(feature = "postgres")]

use forge_module_system::scim::ScimUser;
use forge_module_system::ScimStore;
use forge_module_system::PgCatalog;

fn test_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => None,
    }
}

fn payload(active: bool) -> ScimUser {
    ScimUser {
        external_id: "ext-pg-1".into(),
        user_name: "ada@acme.test".into(),
        email: "ada@acme.test".into(),
        active,
    }
}

#[tokio::test]
async fn scim_apply_is_idempotent_and_deactivation_revokes_sessions() {
    let Some(url) = test_pg_url() else {
        return;
    };
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS forge_scim_users (
             tenant_id text NOT NULL,
             external_id text NOT NULL,
             user_id text NOT NULL,
             active boolean NOT NULL DEFAULT true,
             user_name text NOT NULL DEFAULT '',
             email text NOT NULL DEFAULT '',
             updated_at_unix bigint NOT NULL DEFAULT 0,
             PRIMARY KEY (tenant_id, external_id)
         );",
    )
    .execute(db.pool())
    .await
    .expect("create scim table");
    // The disposable database keeps rows across runs; start from a clean slate
    // for this suite's tenants.
    sqlx::raw_sql("DELETE FROM forge_scim_users WHERE tenant_id IN ('acme', 'other');")
        .execute(db.pool())
        .await
        .expect("reset scim rows");
    let catalog = PgCatalog::new(db.clone());

    let first = catalog.scim_apply("acme", &payload(true)).await.unwrap();
    assert_eq!(first.action, "create");
    assert!(!first.revoke_sessions);

    let again = catalog.scim_apply("acme", &payload(true)).await.unwrap();
    assert_eq!(again.action, "update");
    assert_eq!(again.user_id, first.user_id);

    let off = catalog.scim_apply("acme", &payload(false)).await.unwrap();
    assert!(off.revoke_sessions);
    assert_eq!(off.action, "deactivate");

    use sqlx::Row;
    let (rows, active): (i64, bool) = sqlx::query(
        "SELECT count(*) AS n, bool_or(active) AS any_active
         FROM forge_scim_users WHERE tenant_id = 'acme'",
    )
    .fetch_one(db.pool())
    .await
    .map(|row| (row.get("n"), row.get("any_active")))
    .expect("read scim rows");
    assert_eq!(rows, 1, "replay must not duplicate rows");
    assert!(!active, "deactivation must persist");

    // Another tenant keeps its own row with the same external id.
    let other = catalog.scim_apply("other", &payload(true)).await.unwrap();
    assert_eq!(other.action, "create");
    assert_ne!(other.user_id, first.user_id);
}
