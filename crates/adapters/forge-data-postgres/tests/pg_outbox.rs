//! Postgres outbox. Skips when `FORGE_DATABASE_URL` is unset.

use forge_contracts::events::EventEnvelope;
use forge_data::{Executor, Statement, Transaction, Value};
use forge_data_postgres::{append_event_in, PgDatabase, PgOutboxStore};
use serde_json::json;

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
async fn pg_outbox_append_claim_publish_or_skip() {
    let Some(url) = database_url() else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgOutboxStore::new(&db);
    store.ensure_schema().await.expect("schema");

    let event = EventEnvelope::new("demo.created", json!({"n": 1})).with_id(format!(
        "pg-outbox-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut tx = db.begin().await.expect("begin");
    append_event_in(&tx, &event).await.expect("append_in");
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

#[tokio::test]
async fn pg_outbox_and_row_roll_back_together_or_skip() {
    let Some(url) = database_url() else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return;
    };
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgOutboxStore::new(&db);
    store.ensure_schema().await.expect("schema");

    db.execute(Statement::new(
        "CREATE TABLE IF NOT EXISTS forge_outbox_tx_probe (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL
        )",
        vec![],
    ))
    .await
    .expect("create probe");

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let row_id = format!("row-{nanos}");
    let event =
        EventEnvelope::new("probe.created", json!({"id": row_id})).with_id(format!("evt-{nanos}"));

    let mut tx = db.begin().await.expect("begin");
    tx.execute(Statement::new(
        "INSERT INTO forge_outbox_tx_probe (id, title) VALUES ($1, $2)",
        vec![
            Value::String(row_id.clone()),
            Value::String("temp".into()),
        ],
    ))
    .await
    .expect("insert row");
    append_event_in(&tx, &event).await.expect("append event");
    tx.rollback().await.expect("rollback");

    let row = db
        .fetch_one(Statement::new(
            "SELECT id FROM forge_outbox_tx_probe WHERE id = $1",
            vec![Value::String(row_id)],
        ))
        .await
        .expect("select");
    assert!(row.is_none(), "business row must be absent after rollback");

    let claimed = store.claim_batch(50).await.expect("claim");
    assert!(
        !claimed.iter().any(|e| e.id == event.id),
        "outbox event must be absent after rollback"
    );
}
