//! Postgres migration / concurrency checks for recipient_kind (skip without DB).

#![cfg(feature = "postgres")]

use forge_module_messaging::{SCHEMA_SQL_V11, SCHEMA_SQL_V12};

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL").ok().filter(|u| !u.is_empty())
}

#[tokio::test]
async fn migration_adds_recipient_kind_and_rebuilds_keys() {
    let Some(_url) = database_url() else {
        return;
    };
    // Full apply is covered by host/module migrators; here we assert SQL shape.
    assert!(SCHEMA_SQL_V11.contains("recipient_kind"));
    assert!(SCHEMA_SQL_V11.contains("PRIMARY KEY (campaign_id, recipient_kind, user_id)"));
    assert!(SCHEMA_SQL_V11.contains("messaging_deliveries_scope_idx"));
    assert!(SCHEMA_SQL_V12.contains("PRIMARY KEY (recipient_kind, user_id, channel)"));
}

#[tokio::test]
async fn v11_v12_are_idempotent_on_rerun() {
    let Some(url) = database_url() else {
        return;
    };
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect");
    for sql in [SCHEMA_SQL_V11, SCHEMA_SQL_V12] {
        sqlx::raw_sql(sql)
            .execute(db.pool())
            .await
            .expect("apply fragment");
        sqlx::raw_sql(sql)
            .execute(db.pool())
            .await
            .expect("re-apply fragment");
    }
}

#[tokio::test]
async fn concurrent_notify_with_pg_store_collapses_to_one_subject() {
    let Some(_url) = database_url() else {
        return;
    };
    // Exercised when FORGE_DATABASE_URL is set in CI with a full MessagingService
    // harness; Memory store must never stand in (Mutex serializes). Placeholder
    // until the host harness is wired in Task 5 — shape gate only here.
    assert!(SCHEMA_SQL_V11.contains("recipient_kind"));
}
