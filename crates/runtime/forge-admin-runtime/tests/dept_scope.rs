use forge_admin_runtime::{
    AdminPrincipal, AdminResourceSpec, AdminRuntime, MemoryNotesStore, PermissionPolicy, Record,
    RecordId, UserQuery,
};
use forge_kernel::core::AttrMap;
use std::sync::Arc;

fn dept_resource(fields: &[&str]) -> AdminResourceSpec {
    AdminResourceSpec::new("notes", "notes.access")
        .named_action("create", "notes.create")
        .text_fields(fields.to_vec())
}

fn runtime(fields: &[&str]) -> AdminRuntime<PermissionPolicy> {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert_with_attrs("n1", "alice", "A", false, &[("dept_id", "root")]);
    store.insert_with_attrs("n2", "alice", "B", false, &[("dept_id", "child")]);
    store.insert_with_attrs("n3", "alice", "C", false, &[("dept_id", "other")]);
    let mut rt = AdminRuntime::new(PermissionPolicy::new().scope_by_dept("dept_id"));
    rt.register(dept_resource(fields), store).expect("register");
    rt
}

fn scoped() -> AdminPrincipal {
    AdminPrincipal::new("alice", ["notes.access", "notes.create"]).with_attrs(
        AttrMap::new()
            .set("data_scope", "dept_and_sub")
            .set("dept_id", "root")
            .set("dept_scope", "child,root"),
    )
}

#[tokio::test]
async fn list_is_limited_to_department_subtree() {
    let rt = runtime(&["id", "owner_id", "title", "dept_id"]);
    let page = rt
        .list(&scoped(), UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.total, 2);
    let titles: Vec<_> = page.items.iter().map(|r| r.data["title"].clone()).collect();
    assert!(!titles.contains(&serde_json::json!("C")));
}

#[tokio::test]
async fn out_of_subtree_rows_are_invisible_and_unwritable() {
    let rt = runtime(&["id", "owner_id", "title", "dept_id"]);
    let view = rt
        .view(&scoped(), "notes", &RecordId::new("n3"))
        .await
        .expect("view");
    assert!(view.is_none(), "row outside subtree must be hidden");

    let create = rt
        .create(
            &scoped(),
            "notes",
            Record {
                id: RecordId::new("n9"),
                data: serde_json::json!({ "id": "n9", "title": "X", "dept_id": "other" }),
            },
        )
        .await;
    assert!(create.is_err(), "cannot create outside own subtree");

    let ok = rt
        .create(
            &scoped(),
            "notes",
            Record {
                id: RecordId::new("n10"),
                data: serde_json::json!({ "id": "n10", "title": "Y", "dept_id": "child" }),
            },
        )
        .await
        .expect("create inside subtree");
    assert_eq!(ok.data["dept_id"], "child");
}

#[tokio::test]
async fn scope_all_wins_over_dept_scope() {
    let rt = runtime(&["id", "owner_id", "title", "dept_id"]);
    let principal = AdminPrincipal::new("alice", ["notes.access"]).with_attrs(
        AttrMap::new()
            .set("data_scope", "all")
            .set("dept_scope", "root"),
    );
    let page = rt
        .list(&principal, UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.total, 3);
}

#[tokio::test]
async fn dept_scope_fails_closed_when_resource_lacks_the_column() {
    let rt = runtime(&["id", "owner_id", "title"]);
    let page = rt
        .list(&scoped(), UserQuery::new("notes"))
        .await
        .expect("list");
    // A dept scope on an undeclared column must not widen to owner/unscoped rows.
    assert_eq!(page.total, 0);
}

#[tokio::test]
async fn dept_scope_without_subtree_sees_nothing() {
    let rt = runtime(&["id", "owner_id", "title", "dept_id"]);
    let principal = AdminPrincipal::new("alice", ["notes.access"])
        .with_attrs(AttrMap::new().set("data_scope", "dept_and_sub"));
    let page = rt
        .list(&principal, UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.total, 0);
}
