use forge_admin_runtime::{
    notes_resource, AdminError, AdminPrincipal, AdminRuntime, MemoryNotesStore, Record, RecordId,
    UserQuery,
};
use forge_kernel::core::AttrMap;
use serde_json::json;
use std::sync::Arc;

fn seeded_runtime() -> (
    AdminRuntime<forge_admin_runtime::PermissionPolicy>,
    Arc<MemoryNotesStore>,
) {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "Alice private", false);
    store.insert("n2", "bob", "Bob private", false);
    store.insert("n3", "alice", "Alice draft", false);

    let mut runtime = AdminRuntime::new(forge_admin_runtime::PermissionPolicy::new());
    runtime
        .register(notes_resource(), store.clone())
        .expect("register");
    (runtime, store)
}

#[tokio::test]
async fn no_resource_permission_rejects_list() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["other.thing"]);
    let err = runtime
        .list(&bob, UserQuery::new("notes"))
        .await
        .expect_err("must deny");
    assert_eq!(err, AdminError::Forbidden("resource_access_denied"));
}

#[tokio::test]
async fn record_scope_filters_list() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access"]);
    let page = runtime
        .list(&bob, UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id.0, "n2");
}

#[tokio::test]
async fn scope_all_sees_everything() {
    let (runtime, _) = seeded_runtime();
    let admin = AdminPrincipal::new("admin", ["notes.access"])
        .with_attrs(AttrMap::new().set("data_scope", "all"));
    let page = runtime
        .list(&admin, UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.items.len(), 3);
}

#[tokio::test]
async fn find_out_of_scope_returns_none() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access"]);
    let found = runtime
        .view(&bob, "notes", &RecordId::new("n1"))
        .await
        .expect("view");
    assert!(found.is_none());
}

#[tokio::test]
async fn find_own_record_ok() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access"]);
    let found = runtime
        .view(&bob, "notes", &RecordId::new("n2"))
        .await
        .expect("view")
        .expect("row");
    assert_eq!(found.data["title"], json!("Bob private"));
}

#[tokio::test]
async fn field_without_permission_is_stripped() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access"]);
    let found = runtime
        .view(&bob, "notes", &RecordId::new("n2"))
        .await
        .expect("view")
        .expect("row");
    assert!(found.data.get("internal_score").is_none());
    assert!(found.data.get("title").is_some());
}

#[tokio::test]
async fn field_with_permission_is_kept() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access", "notes.field.internal_score"]);
    let found = runtime
        .view(&bob, "notes", &RecordId::new("n2"))
        .await
        .expect("view")
        .expect("row");
    assert_eq!(found.data["internal_score"], json!(0));
}

#[tokio::test]
async fn action_without_permission_denied() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access"]);
    let err = runtime
        .run_action(&bob, "notes", "publish", &RecordId::new("n2"), |rec| {
            if let Some(obj) = rec.data.as_object_mut() {
                obj.insert("published".into(), json!(true));
            }
            Ok(())
        })
        .await
        .expect_err("deny publish");
    assert_eq!(err, AdminError::Forbidden("action_denied"));
}

#[tokio::test]
async fn undeclared_action_default_deny() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access", "notes.hack"]);
    let err = runtime
        .run_action(&bob, "notes", "hack", &RecordId::new("n2"), |_| Ok(()))
        .await
        .expect_err("undeclared");
    assert_eq!(err, AdminError::Forbidden("action_undeclared"));
}

#[tokio::test]
async fn publish_with_permission_on_own_record() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access", "notes.publish"]);
    let updated = runtime
        .run_action(&bob, "notes", "publish", &RecordId::new("n2"), |rec| {
            if let Some(obj) = rec.data.as_object_mut() {
                obj.insert("published".into(), json!(true));
            }
            Ok(())
        })
        .await
        .expect("publish");
    assert_eq!(updated.data["published"], json!(true));
    let again = runtime
        .view(&bob, "notes", &RecordId::new("n2"))
        .await
        .expect("view")
        .expect("row");
    assert_eq!(again.data["published"], json!(true));
}

#[tokio::test]
async fn publish_on_others_record_denied_even_with_action() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access", "notes.publish"]);
    let err = runtime
        .run_action(&bob, "notes", "publish", &RecordId::new("n1"), |_| Ok(()))
        .await
        .expect_err("record scope");
    assert_eq!(err, AdminError::Forbidden("record_out_of_scope"));
}

#[tokio::test]
async fn wildcard_permission_grants_access() {
    let (runtime, _) = seeded_runtime();
    let root =
        AdminPrincipal::new("root", ["*"]).with_attrs(AttrMap::new().set("data_scope", "all"));
    let page = runtime
        .list(&root, UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.items.len(), 3);
}

#[tokio::test]
async fn create_update_delete_round_trip() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new(
        "bob",
        [
            "notes.access",
            "notes.create",
            "notes.update",
            "notes.delete",
        ],
    );

    let created = runtime
        .create(
            &bob,
            "notes",
            Record {
                id: RecordId::new("n-new"),
                data: json!({
                    "id": "n-new",
                    "owner_id": "bob",
                    "title": "fresh",
                    "published": false,
                }),
            },
        )
        .await
        .expect("create");
    assert_eq!(created.data["title"], json!("fresh"));

    let updated = runtime
        .update(
            &bob,
            "notes",
            Record {
                id: RecordId::new("n-new"),
                data: json!({
                    "id": "n-new",
                    "owner_id": "bob",
                    "title": "renamed",
                    "published": false,
                }),
            },
        )
        .await
        .expect("update");
    assert_eq!(updated.data["title"], json!("renamed"));

    runtime
        .delete(&bob, "notes", &RecordId::new("n-new"))
        .await
        .expect("delete");
    assert!(runtime
        .view(&bob, "notes", &RecordId::new("n-new"))
        .await
        .expect("view")
        .is_none());
}

#[tokio::test]
async fn create_out_of_scope_denied() {
    let (runtime, _) = seeded_runtime();
    let bob = AdminPrincipal::new("bob", ["notes.access", "notes.create"]);
    let err = runtime
        .create(
            &bob,
            "notes",
            Record {
                id: RecordId::new("n-alice"),
                data: json!({
                    "id": "n-alice",
                    "owner_id": "alice",
                    "title": "steal",
                    "published": false,
                }),
            },
        )
        .await
        .expect_err("scope");
    assert_eq!(err, AdminError::Forbidden("record_out_of_scope"));
}

#[test]
fn attrs_bound_scope_compiles_into_query_placeholder() {
    use forge_admin_runtime::RecordScope;
    use forge_data::{Condition, SelectQuery};

    let scope = RecordScope::AttrsBound {
        attrs: vec![
            ("site".into(), "east".into()),
            ("region".into(), "cn".into()),
        ],
    };
    let cond = scope.to_condition().expect("and");
    assert!(matches!(cond, Condition::And(_)));

    let stmt = SelectQuery::from("notes").filter(cond).compile();
    assert!(stmt.sql.contains("site = $1"));
    assert!(stmt.sql.contains("region = $2"));
    assert!(stmt.sql.contains(" AND "));
    assert_eq!(stmt.parameters.len(), 2);
}
