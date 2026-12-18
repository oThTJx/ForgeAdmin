use forge_contracts::capability::TenantScope;
use forge_data::{Executor, MemoryDatabase, Statement, Transaction, Value};
use forge_events::{
    EventEnvelope, MemoryOutboxStore, OutboxRelay, OutboxStore, RecordingPublisher,
};
use serde_json::json;

#[tokio::test]
async fn event_and_business_row_commit_together() {
    let db = MemoryDatabase::new();
    let store = MemoryOutboxStore::new(db.clone());
    let mut tx = db.begin();

    tx.execute(Statement::new(
        "INSERT",
        vec![
            Value::String("biz:1".into()),
            Value::Json(json!({"ok": true})),
        ],
    ))
    .await
    .unwrap();
    store
        .append_in(
            &tx,
            EventEnvelope::new(TenantScope::Global, "demo.created", json!({"id": "1"})),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let biz = db
        .fetch_one(Statement::new("GET", vec![Value::String("biz:1".into())]))
        .await
        .unwrap();
    assert!(biz.is_some());
    let claimed = store.claim_batch(10).await.unwrap();
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].name, "demo.created");
}

#[tokio::test]
async fn rollback_removes_business_and_outbox() {
    let db = MemoryDatabase::new();
    let store = MemoryOutboxStore::new(db.clone());
    let mut tx = db.begin();

    tx.execute(Statement::new(
        "INSERT",
        vec![
            Value::String("biz:2".into()),
            Value::Json(json!({"ok": true})),
        ],
    ))
    .await
    .unwrap();
    store
        .append_in(
            &tx,
            EventEnvelope::new(TenantScope::Global, "demo.created", json!({"id": "2"})),
        )
        .await
        .unwrap();
    tx.rollback().await.unwrap();

    let biz = db
        .fetch_one(Statement::new("GET", vec![Value::String("biz:2".into())]))
        .await
        .unwrap();
    assert!(biz.is_none());
    assert!(store.claim_batch(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn relay_marks_published_only_after_ack() {
    let db = MemoryDatabase::new();
    let store = MemoryOutboxStore::new(db.clone());
    let publisher = RecordingPublisher::shared();
    let relay = OutboxRelay::new(store.clone(), publisher.clone());

    let mut tx = db.begin();
    let event = EventEnvelope::new(TenantScope::Global, "demo.created", json!({})).with_id("e-ack");
    store.append_in(&tx, event.clone()).await.unwrap();
    tx.commit().await.unwrap();

    publisher.fail_next("e-ack");
    let failed = relay.publish_batch(10).await.unwrap();
    assert_eq!(failed.claimed, 1);
    assert_eq!(failed.failed, 1);
    assert_eq!(failed.published, 0);
    assert!(publisher.published_ids().is_empty());

    // Failed events return to pending and can be retried.
    let ok = relay.publish_batch(10).await.unwrap();
    assert_eq!(ok.published, 1);
    assert_eq!(publisher.published_ids(), vec!["e-ack".to_string()]);
}

#[tokio::test]
async fn duplicate_relay_after_crash_is_idempotent() {
    let db = MemoryDatabase::new();
    let store = MemoryOutboxStore::new(db.clone());
    let publisher = RecordingPublisher::shared();
    let relay = OutboxRelay::new(store.clone(), publisher.clone());

    let mut tx = db.begin();
    store
        .append_in(
            &tx,
            EventEnvelope::new(TenantScope::Global, "demo.created", json!({})).with_id("e-dup"),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let first = relay.publish_batch(10).await.unwrap();
    assert_eq!(first.published, 1);

    // Simulate crash before mark_published by re-claiming a published-looking
    // path: insert a claimed duplicate attempt that the publisher already saw.
    let mut tx = db.begin();
    store
        .append_in(
            &tx,
            EventEnvelope::new(TenantScope::Global, "demo.created", json!({})).with_id("e-dup"),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let second = relay.publish_batch(10).await.unwrap();
    assert_eq!(second.claimed, 1);
    assert_eq!(second.already_published, 1);
    assert_eq!(second.published, 0);
    assert_eq!(publisher.published_ids().len(), 1);
}
