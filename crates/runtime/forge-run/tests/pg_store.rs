//! PgRunStore live path. Soft-skips without `FORGE_DATABASE_URL`.

#![cfg(feature = "postgres")]

use forge_kernel::core::Identity;
use forge_run::{
    NewRun, PgRunStore, RunLifecycleStore, RunStatus, RunStore, AGENT_RUN_SCHEMA_SQL,
};
use serde_json::json;

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

#[tokio::test(flavor = "multi_thread")]
async fn pg_run_store_create_cas_checkpoint_and_lifecycle() {
    let Some(url) = database_url() else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };

    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect");
    let store = PgRunStore::shared(&db);
    store.ensure_schema().await.expect("schema");
    assert!(AGENT_RUN_SCHEMA_SQL.contains("completed_at"));

    let id = store
        .create(NewRun {
            kind: "case.analysis".into(),
            input: json!({"n": 1}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: Some(format!("pg-store-test-{}", uuid::Uuid::new_v4())),
        })
        .expect("create");

    store
        .transition(&id, RunStatus::Pending, RunStatus::Running)
        .expect("pending→running");
    let conflict = store.transition(&id, RunStatus::Pending, RunStatus::Running);
    assert!(conflict.is_err(), "CAS must fail on stale expected");

    store
        .checkpoint(&id, 1, json!({"ok": true}))
        .expect("checkpoint");
    let loaded = store.load(&id).expect("load");
    assert_eq!(loaded.status, RunStatus::Running);
    assert_eq!(loaded.current_step, 1);

    store
        .transition(&id, RunStatus::Running, RunStatus::Succeeded)
        .expect("running→succeeded");
    assert!(store.completed_at(&id).is_some());
    assert!(store.list_ids().iter().any(|x| x == &id));

    store.delete(&id).expect("delete");
    assert!(store.load(&id).is_err());
}
