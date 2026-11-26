use forge_admin::{
    notes_resource, AdminError, AdminPrincipal, AdminRuntime, MemoryNotesStore, RecordId,
    UserQuery,
};
use serde_json::json;
use std::sync::Arc;

fn seeded_runtime() -> (AdminRuntime<forge_admin::PermissionPolicy>, Arc<MemoryNotesStore>) {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "Alice private", false);
    store.insert("n2", "bob", "Bob private", false);
    store.insert("n3", "alice", "Alice draft", false);

    let mut runtime = AdminRuntime::new(forge_admin::PermissionPolicy::new());
    runtime.register(notes_resource(), store.clone());
    (runtime, store)
}

#[test]
fn no_resource_permission_rejects_list() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["other.thing"]);
    let err = runtime
        .list(
            &bob,
            UserQuery {
                resource_id: "notes".into(),
                limit: None,
            },
        )
        .expect_err("must deny");
    assert_eq!(err, AdminError::Forbidden("resource_access_denied"));
}

#[test]
fn record_scope_filters_list() {
    let (runtime, _) = seeded_runtime();
    // Bob can access notes but has no notes.scope.all → OwnerOnly.
    let bob = AdminPrincipal::new("bob", ["notes.access"]);
    let rows = runtime
        .list(
            &bob,
            UserQuery {
                resource_id: "notes".into(),
                limit: None,
            },
        )
        .expect("list");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id.0, "n2");
}

#[test]
fn scope_all_sees_everything() {
    let (runtime, _) = seeded_runtime();
    let admin = AdminPrincipal::new("admin", ["notes.access", "notes.scope.all"]);
    let rows = runtime
        .list(
            &admin,
            UserQuery {
                resource_id: "notes".into(),
                limit: None,
            },
        )
        .expect("list");
    assert_eq!(rows.len(), 3);
}

#[test]
fn find_out_of_scope_returns_none() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access"]);
    // Alice's note — Bob must not learn it exists.
    let found = runtime
        .view(&bob, "notes", &RecordId::new("n1"))
        .expect("view");
    assert!(found.is_none());
}

#[test]
fn find_own_record_ok() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access"]);
    let found = runtime
        .view(&bob, "notes", &RecordId::new("n2"))
        .expect("view")
        .expect("row");
    assert_eq!(found.data["title"], json!("Bob private"));
}

#[test]
fn action_without_permission_denied() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access"]); // no notes.publish
    let err = runtime
        .run_action(
            &bob,
            "notes",
            "publish",
            &RecordId::new("n2"),
            |rec| {
                if let Some(obj) = rec.data.as_object_mut() {
                    obj.insert("published".into(), json!(true));
                }
                Ok(())
            },
        )
        .expect_err("deny publish");
    assert_eq!(err, AdminError::Forbidden("action_denied"));
}

#[test]
fn undeclared_action_default_deny() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access", "notes.hack"]);
    let err = runtime
        .run_action(&bob, "notes", "hack", &RecordId::new("n2"), |_| Ok(()))
        .expect_err("undeclared");
    assert_eq!(err, AdminError::Forbidden("action_undeclared"));
}

#[test]
fn publish_with_permission_on_own_record() {
    let (runtime, store) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access", "notes.publish"]);
    let updated = runtime
        .run_action(
            &bob,
            "notes",
            "publish",
            &RecordId::new("n2"),
            |rec| {
                if let Some(obj) = rec.data.as_object_mut() {
                    obj.insert("published".into(), json!(true));
                }
                Ok(())
            },
        )
        .expect("publish");
    assert_eq!(updated.data["published"], json!(true));
    store.upsert_record(&updated);
}

#[test]
fn publish_on_others_record_denied_even_with_action() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access", "notes.publish"]);
    let err = runtime
        .run_action(
            &bob,
            "notes",
            "publish",
            &RecordId::new("n1"),
            |_| Ok(()),
        )
        .expect_err("record scope");
    assert_eq!(err, AdminError::Forbidden("record_out_of_scope"));
}
