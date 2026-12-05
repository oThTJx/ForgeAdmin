#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_kernel::core::Identity;
use forge_run::{PgDedupe, PgRunStore, RunTrigger, TriggerRequest};
use serde_json::json;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn postgres_dedupe_returns_existing_run_after_restart() {
    let Some(url) = std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
    else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgRunStore::shared(&db);
    store.ensure_schema().await.expect("schema");
    let first = RunTrigger::new(store.clone(), Arc::new(PgDedupe::new(&db)), true);
    let request = || TriggerRequest {
        kind: "case.analysis".into(),
        input: json!({"case":"pg"}),
        dedupe_key: Some(format!("pg-trigger-{}", std::process::id())),
        created_by: Identity::default(),
        tenant: None,
    };
    let created = first.trigger(request()).expect("first");
    let restarted = RunTrigger::new(store, Arc::new(PgDedupe::new(&db)), true);
    let duplicate = restarted.trigger(request()).expect("duplicate");
    assert_eq!(created.run_id, duplicate.run_id);
    assert!(!duplicate.created);
}
