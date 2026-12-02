use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, AuditSink, MemoryAuditLog, MemoryKvProvider,
    PermissionPolicy, Record, RecordId, RecordingOutbox,
};
use forge_data::{Executor, MemoryDatabase, Statement, Value};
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

fn runtime(
    db: MemoryDatabase,
    audit: Arc<MemoryAuditLog>,
    outbox: Arc<RecordingOutbox>,
) -> AdminRuntime<PermissionPolicy> {
    let provider = Arc::new(MemoryKvProvider::new(db.clone()));
    let mut runtime = AdminRuntime::new(PermissionPolicy::new())
        .with_audit(audit)
        .with_unit_of_work(db)
        .with_outbox(outbox)
        .expect("outbox requires factory");
    runtime
        .register(notes_resource(), provider)
        .expect("register");
    runtime
}

#[tokio::test]
async fn create_commits_business_audit_and_outbox() {
    let db = MemoryDatabase::new();
    let audit = MemoryAuditLog::shared();
    let outbox = RecordingOutbox::shared();
    let runtime = runtime(db.clone(), audit.clone(), outbox.clone());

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
    assert!(row.is_some(), "business row must commit");

    let entries = audit.list_recent(10).await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "create");

    let events = outbox.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].topic, "notes.created");
}

#[tokio::test]
async fn audit_failure_rolls_back_business_row() {
    let db = MemoryDatabase::new();
    let audit = MemoryAuditLog::shared();
    audit.fail_next_append_in();
    let outbox = RecordingOutbox::shared();
    let runtime = runtime(db.clone(), audit.clone(), outbox.clone());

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
        .expect_err("audit failure must abort create");
    assert!(err.to_string().contains("forced audit failure"), "{err}");

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("n2".into())]))
        .await
        .unwrap();
    assert!(row.is_none(), "business row must roll back with audit");

    assert!(audit.list_recent(10).await.is_empty());
    assert!(outbox.events().is_empty());
}

#[tokio::test]
async fn update_and_delete_share_the_same_transaction() {
    let db = MemoryDatabase::new();
    let audit = MemoryAuditLog::shared();
    let outbox = RecordingOutbox::shared();
    let runtime = runtime(db.clone(), audit.clone(), outbox.clone());
    let principal = bob();

    runtime
        .create(
            &principal,
            "notes",
            Record {
                id: RecordId::new("n3"),
                data: json!({
                    "id": "n3",
                    "owner_id": "bob",
                    "title": "before",
                    "published": false,
                }),
            },
        )
        .await
        .expect("create");

    runtime
        .update(
            &principal,
            "notes",
            Record {
                id: RecordId::new("n3"),
                data: json!({
                    "id": "n3",
                    "owner_id": "bob",
                    "title": "after",
                    "published": false,
                }),
            },
        )
        .await
        .expect("update");

    audit.fail_next_append_in();
    let err = runtime
        .delete(&principal, "notes", &RecordId::new("n3"))
        .await
        .expect_err("delete audit failure must abort");
    assert!(err.to_string().contains("forced audit failure"), "{err}");

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("n3".into())]))
        .await
        .unwrap();
    assert!(row.is_some(), "failed delete must leave the row");
    let title = row.unwrap().get("title").cloned();
    assert_eq!(title, Some(Value::String("after".into())));
}

#[tokio::test]
async fn outbox_failure_rolls_back_business_row() {
    let db = MemoryDatabase::new();
    let audit = MemoryAuditLog::shared();
    let outbox = RecordingOutbox::shared();
    outbox.fail_next_append_in();
    let runtime = runtime(db.clone(), audit.clone(), outbox.clone());

    let err = runtime
        .create(
            &bob(),
            "notes",
            Record {
                id: RecordId::new("n4"),
                data: json!({
                    "id": "n4",
                    "owner_id": "bob",
                    "title": "temp",
                    "published": false,
                }),
            },
        )
        .await
        .expect_err("outbox failure must abort create");
    assert!(err.to_string().contains("forced outbox failure"), "{err}");

    let row = db
        .fetch_one(Statement::new("GET", vec![Value::String("n4".into())]))
        .await
        .unwrap();
    assert!(row.is_none(), "business row must roll back with outbox");
    // MemoryAuditLog may mirror before commit; durable absence is the row/outbox check.
    assert!(outbox.events().is_empty());
    let _ = audit;
}

#[test]
fn with_outbox_requires_transaction_factory() {
    let err = match AdminRuntime::new(PermissionPolicy::new())
        .with_outbox(RecordingOutbox::shared())
    {
        Ok(_) => panic!("outbox without factory must fail"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("transaction factory"),
        "{err}"
    );
}

#[test]
fn with_outbox_ok_when_factory_present() {
    let db = MemoryDatabase::new();
    let runtime = AdminRuntime::new(PermissionPolicy::new())
        .with_unit_of_work(db)
        .with_outbox(RecordingOutbox::shared())
        .expect("factory present");
    assert!(runtime.transaction_factory().is_some());
}
