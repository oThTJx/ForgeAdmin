use forge_admin_runtime::{
    notes_resource, ActionContext, ActionFuture, ActionHandler, ActionOutcome, AdminActionSpec,
    AdminError, AdminPrincipal, AdminRuntime, AuditSink, MemoryAuditLog, MemoryKvProvider,
    MemoryNotesStore, PermissionPolicy, Record, RecordId, ResourceDataProvider,
};
use forge_data::{Executor, MemoryDatabase, Statement, Value as DataValue};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn alice() -> AdminPrincipal {
    AdminPrincipal::new(
        "alice",
        [
            "notes.access",
            "notes.create",
            "notes.update",
            "notes.publish",
            "notes.archive",
            "notes.reindex",
            "notes.field.internal_score",
        ],
    )
}

fn viewer() -> AdminPrincipal {
    AdminPrincipal::new("alice", ["notes.access"])
}

fn notes_spec() -> forge_admin_runtime::AdminResourceSpec {
    notes_resource()
        .action(AdminActionSpec::bulk("archive").permission("notes.archive"))
        .action(
            AdminActionSpec::page("reindex")
                .permission("notes.reindex")
                .require_idempotency()
                .require_audit()
                .transactional(true),
        )
        .action(
            AdminActionSpec::record("secret_op")
                .permission("notes.secret")
                .visible(true),
        )
}

struct EchoInput;

impl ActionHandler for EchoInput {
    fn invoke<'a>(&'a self, ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome> {
        Box::pin(async move { Ok(ActionOutcome::new(ctx.input.clone())) })
    }
}

struct PublishNote {
    store: Arc<MemoryNotesStore>,
}

impl ActionHandler for PublishNote {
    fn invoke<'a>(&'a self, ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome> {
        Box::pin(async move {
            let record = ctx.record.ok_or(AdminError::RecordNotFound)?;
            let mut data = record.data.clone();
            data["published"] = json!(true);
            self.store.upsert_record(&Record {
                id: record.id.clone(),
                data: data.clone(),
            });
            Ok(ActionOutcome::new(json!({ "published": true })).with_after(data))
        })
    }
}

struct BulkArchive;

impl ActionHandler for BulkArchive {
    fn invoke<'a>(&'a self, ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome> {
        Box::pin(async move {
            let ids: Vec<String> = ctx.records.iter().map(|r| r.id.0.clone()).collect();
            Ok(ActionOutcome::new(json!({ "archived": ids })))
        })
    }
}

struct CountingPage {
    hits: Arc<AtomicUsize>,
}

impl ActionHandler for CountingPage {
    fn invoke<'a>(&'a self, _ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome> {
        let hits = self.hits.clone();
        Box::pin(async move {
            let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(ActionOutcome::new(json!({ "n": n })))
        })
    }
}

struct TxPublish;

impl ActionHandler for TxPublish {
    fn invoke<'a>(&'a self, ctx: ActionContext<'a>) -> ActionFuture<'a, ActionOutcome> {
        Box::pin(async move {
            let tx = ctx
                .tx
                .ok_or_else(|| AdminError::Message("expected transaction".into()))?;
            let record = ctx.record.ok_or(AdminError::RecordNotFound)?;
            let mut data = record.data.clone();
            data["published"] = json!(true);
            tx.execute(Statement::new(
                "DELETE",
                vec![DataValue::String(record.id.0.clone())],
            ))
            .await
            .map_err(|e| AdminError::Message(e.to_string()))?;
            tx.execute(Statement::new(
                "INSERT",
                vec![
                    DataValue::String(record.id.0.clone()),
                    DataValue::Json(data.clone()),
                ],
            ))
            .await
            .map_err(|e| AdminError::Message(e.to_string()))?;
            Ok(ActionOutcome::new(json!({ "ok": true })).with_after(data))
        })
    }
}

#[tokio::test]
async fn action_without_permission_is_denied() {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "draft", false);
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime
        .register(notes_spec(), store.clone())
        .expect("register");
    runtime.register_action("notes", "publish", Arc::new(PublishNote { store }));

    let err = runtime
        .invoke_record_action(
            &viewer(),
            "notes",
            "n1",
            "publish",
            json!({}),
            None,
        )
        .await
        .expect_err("denied");
    assert_eq!(err, AdminError::Forbidden("action_denied"));
}

#[tokio::test]
async fn visible_but_inaccessible_action_hidden_in_metadata() {
    let store = Arc::new(MemoryNotesStore::new());
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime.register(notes_spec(), store).expect("register");

    let visible = runtime
        .visible_actions("notes", &viewer())
        .expect("meta");
    assert!(
        !visible.iter().any(|a| a.name == "publish"),
        "inaccessible publish must stay hidden"
    );
    assert!(
        !visible.iter().any(|a| a.name == "secret_op"),
        "inaccessible secret_op must stay hidden"
    );

    let full = runtime.visible_actions("notes", &alice()).expect("meta");
    assert!(full.iter().any(|a| a.name == "publish"));
    assert!(
        !full.iter().any(|a| a.name == "secret_op"),
        "missing permission still hides secret_op"
    );
}

#[tokio::test]
async fn record_action_receives_only_authorized_input_fields() {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "draft", false);
    let mut runtime = AdminRuntime::new(PermissionPolicy::new())
        .with_audit(MemoryAuditLog::shared())
        .with_unit_of_work(MemoryDatabase::new());
    runtime
        .register(notes_spec(), store.clone())
        .expect("register");
    runtime.register_action("notes", "publish", Arc::new(EchoInput));

    let limited = AdminPrincipal::new(
        "alice",
        [
            "notes.access",
            "notes.publish",
            // no notes.field.internal_score
        ],
    );
    let err = runtime
        .invoke_record_action(
            &limited,
            "notes",
            "n1",
            "publish",
            json!({ "title": "ok", "internal_score": 9 }),
            None,
        )
        .await
        .expect_err("field denied");
    assert_eq!(err, AdminError::Forbidden("field_denied"));

    let ok = runtime
        .invoke_record_action(
            &alice(),
            "notes",
            "n1",
            "publish",
            json!({ "title": "ok", "internal_score": 9 }),
            None,
        )
        .await
        .expect("invoke");
    assert_eq!(ok["title"], "ok");
    assert_eq!(ok["internal_score"], 9);
}

#[tokio::test]
async fn bulk_action_authorizes_each_selected_record() {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "Alice note", false);
    store.insert("n2", "bob", "Bob note", false);
    let mut runtime = AdminRuntime::new(PermissionPolicy::new())
        .with_audit(MemoryAuditLog::shared())
        .with_unit_of_work(MemoryDatabase::new());
    runtime
        .register(notes_spec(), store)
        .expect("register");
    runtime.register_action("notes", "archive", Arc::new(BulkArchive));

    let alice = AdminPrincipal::new(
        "alice",
        ["notes.access", "notes.archive"],
    );
    let err = runtime
        .invoke_bulk_action(
            &alice,
            "notes",
            "archive",
            &["n1".into(), "n2".into()],
            json!({}),
            None,
        )
        .await
        .expect_err("bob's note out of scope");
    assert!(matches!(err, AdminError::Forbidden(_)), "{err}");

    let ok = runtime
        .invoke_bulk_action(
            &alice,
            "notes",
            "archive",
            &["n1".into()],
            json!({}),
            None,
        )
        .await
        .expect("own records");
    assert_eq!(ok["archived"], json!(["n1"]));
}

#[tokio::test]
async fn audit_failure_rolls_back_action_transaction() {
    let db = MemoryDatabase::new();
    let audit = MemoryAuditLog::shared();
    let provider = Arc::new(MemoryKvProvider::new(db.clone()));
    let mut runtime = AdminRuntime::new(PermissionPolicy::new())
        .with_audit(audit.clone())
        .with_unit_of_work(db.clone());
    runtime
        .register(notes_spec(), provider.clone())
        .expect("register");
    runtime.register_action("notes", "publish", Arc::new(TxPublish));

    provider
        .create(Record {
            id: RecordId::new("n1"),
            data: json!({
                "id": "n1",
                "owner_id": "alice",
                "title": "draft",
                "published": false,
            }),
        })
        .await
        .expect("seed");

    audit.fail_next_append_in();
    let err = runtime
        .invoke_record_action(
            &alice(),
            "notes",
            "n1",
            "publish",
            json!({}),
            None,
        )
        .await
        .expect_err("audit failure");
    assert!(err.to_string().contains("forced audit failure"), "{err}");

    let row = db
        .fetch_one(Statement::new(
            "GET",
            vec![DataValue::String("n1".into())],
        ))
        .await
        .unwrap()
        .expect("row must remain");
    let published = row.get("published").cloned();
    assert_eq!(
        published,
        Some(DataValue::Bool(false)),
        "publish must roll back with audit"
    );
    assert!(audit.list_recent(10).await.is_empty());
}

#[tokio::test]
async fn duplicate_idempotency_key_returns_original_result() {
    let db = MemoryDatabase::new();
    let audit = MemoryAuditLog::shared();
    let provider = Arc::new(MemoryKvProvider::new(db.clone()));
    let hits = Arc::new(AtomicUsize::new(0));
    let mut runtime = AdminRuntime::new(PermissionPolicy::new())
        .with_audit(audit)
        .with_unit_of_work(db);
    runtime
        .register(notes_spec(), provider)
        .expect("register");
    runtime.register_action(
        "notes",
        "reindex",
        Arc::new(CountingPage {
            hits: hits.clone(),
        }),
    );

    let first = runtime
        .invoke_page_action(
            &alice(),
            "notes",
            "reindex",
            json!({}),
            Some("idem-1"),
        )
        .await
        .expect("first");
    assert_eq!(first["n"], 1);

    let second = runtime
        .invoke_page_action(
            &alice(),
            "notes",
            "reindex",
            json!({}),
            Some("idem-1"),
        )
        .await
        .expect("replay");
    assert_eq!(second, first);
    assert_eq!(hits.load(Ordering::SeqCst), 1, "handler must not re-run");
}
