//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-data-postgres --test pg_outbox -- --ignored`

use forge_contracts::events::EventEnvelope;
use forge_data_postgres::{PgDatabase, PgOutboxStore};
use serde_json::json;

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_outbox_append_claim_publish() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgOutboxStore::new(&db);
    store.ensure_schema().await.expect("schema");

    let event = EventEnvelope::new("demo.created", json!({"n": 1}))
        .with_id(format!("pg-outbox-{}", uuid::Uuid::new_v4()));
    let mut tx = db.pool().begin().await.expect("begin");
    store.append_in_tx(&mut tx, &event).await.expect("append");
    tx.commit().await.expect("commit");

    let claimed = store.claim_batch(10).await.expect("claim");
    assert!(claimed.iter().any(|e| e.id == event.id));
    store
        .mark_published(&[event.id.clone()])
        .await
        .expect("publish");

    let again = store.claim_batch(10).await.expect("claim again");
    assert!(!again.iter().any(|e| e.id == event.id));
}
