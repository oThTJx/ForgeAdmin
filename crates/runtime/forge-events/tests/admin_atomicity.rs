use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, AuditSink, MemoryAuditLog, MemoryKvProvider,
    PermissionPolicy, Record, RecordId,
};
use forge_data::{Executor, MemoryDatabase, Statement, Value};
use forge_events::{MemoryOutboxStore, OutboxAppenderAdapter, OutboxStore};
use serde_json::json;
use std::sync::Arc;

fn bob() -> AdminPrincipal {
    AdminPrincipal::new(
        "bob",
        [
            "notes.access",
            "notes.create",
            "notes.update",
            "notes.delete",
        ],
    )
}

#[tokio::test]
async fn admin_crud_commits_audit_and_outbox_together() {
    let db = MemoryDatabase::new();
    let audit = MemoryAuditLog::shared();
    let store = MemoryOutboxStore::shared(db.clone());
    let appender = Arc::new(OutboxAppenderAdapter::new(store.clone()));
    let provider = Arc::new(MemoryKvProvider::new(db.clone()));
    let mut runtime = AdminRuntime::new(PermissionPolicy::new())
        .with_audit(audit.clone())
        .with_unit_of_work(db.clone())
        .with_outbox(appender)
        .expect("outbox requires factory");
    runtime
        .register(notes_resource(), provider)
        .expect("register");

    runtime
        .create(
            &bob(),
            "notes",
            Record {
                id: RecordId::new("n1"),
                data: json!({
                    "id": "n1",
                    "owner_id": "bob",
                    "title": "ok",
                    "published": false,
                }),
            },
        )
        .await
        .expect("create");

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("n1".into())]))
        .await
        .unwrap();
    assert!(row.is_some());
    assert_eq!(audit.list_recent(10).await.len(), 1);

    let events = store.claim_batch(10).await.unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].name, "notes.created");
}

#[tokio::test]
async fn admin_audit_failure_rolls_back_outbox() {
    let db = MemoryDatabase::new();
    let audit = MemoryAuditLog::shared();
    audit.fail_next_append_in();
    let store = MemoryOutboxStore::shared(db.clone());
    let appender = Arc::new(OutboxAppenderAdapter::new(store.clone()));
    let provider = Arc::new(MemoryKvProvider::new(db.clone()));
    let mut runtime = AdminRuntime::new(PermissionPolicy::new())
        .with_audit(audit.clone())
        .with_unit_of_work(db.clone())
        .with_outbox(appender)
        .expect("outbox requires factory");
    runtime
        .register(notes_resource(), provider)
        .expect("register");

    let err = runtime
        .create(
            &bob(),
            "notes",
            Record {
                id: RecordId::new("n2"),
                data: json!({
                    "id": "n2",
                    "owner_id": "bob",
                    "title": "temp",
                    "published": false,
                }),
            },
        )
        .await
        .expect_err("must fail");
    assert!(err.to_string().contains("forced audit failure"), "{err}");

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("n2".into())]))
        .await
        .unwrap();
    assert!(row.is_none());
    assert!(store.claim_batch(10).await.unwrap().is_empty());
}
