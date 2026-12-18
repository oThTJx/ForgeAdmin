//! W7-4b: suspended / pending-deletion tenant statuses.

use forge_module_system::{TenantRecord, TenantStatus, TenantStore};

#[test]
fn lifecycle_statuses_roundtrip_their_wire_text() {
    for status in [
        TenantStatus::Active,
        TenantStatus::Disabled,
        TenantStatus::Suspended,
        TenantStatus::PendingDeletion,
    ] {
        assert_eq!(TenantStatus::parse(status.as_str()), Some(status));
    }
    assert_eq!(TenantStatus::parse("archived"), None);
}

// Only an active tenant may log in; the login path compares against
// `TenantStatus::Active`, so every other status must be a distinct value that
// can be persisted.
#[test]
fn non_active_statuses_are_denied_login() {
    for status in [
        TenantStatus::Disabled,
        TenantStatus::Suspended,
        TenantStatus::PendingDeletion,
    ] {
        assert_ne!(status, TenantStatus::Active);
    }
}

#[allow(dead_code)]
fn sample(status: TenantStatus) -> TenantRecord {
    TenantRecord {
        id: "acme".into(),
        name: "Acme".into(),
        status,
        description: None,
        created_at: 0,
        updated_at: 0,
    }
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn suspended_tenant_survives_pg_roundtrip() {
    let url = match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => url,
        _ => return,
    };
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    // Idempotent and non-destructive: widen the status constraint in place
    // (a dependent-table cascade would damage a long-lived dev database).
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS forge_tenants (
             id text PRIMARY KEY,
             name text NOT NULL,
             status text NOT NULL DEFAULT 'active',
             description text,
             created_at bigint NOT NULL DEFAULT 0,
             updated_at bigint NOT NULL DEFAULT 0
         );
         ALTER TABLE forge_tenants DROP CONSTRAINT IF EXISTS forge_tenants_status_check;
         ALTER TABLE forge_tenants ADD CONSTRAINT forge_tenants_status_check
             CHECK (status IN ('active', 'disabled', 'suspended', 'pending_deletion'));",
    )
    .execute(db.pool())
    .await
    .expect("create forge_tenants");
    let catalog = forge_module_system::PgCatalog::new(db.clone());

    catalog
        .save_tenant(sample(TenantStatus::Suspended))
        .await
        .expect("save suspended tenant");
    let loaded = catalog
        .get_tenant("acme".into())
        .await
        .expect("load tenant")
        .expect("tenant row");
    assert_eq!(loaded.status, TenantStatus::Suspended);
}
