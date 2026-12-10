use forge_admin_runtime::{
    AdminError, AdminPrincipal, AdminResourceSpec, AdminRuntime, MemoryNotesStore,
    PermissionPolicy, ResourceDataProvider, UserQuery,
};
use std::sync::Arc;

fn soft_resource() -> AdminResourceSpec {
    AdminResourceSpec::new("notes", "notes.access")
        .named_action("create", "notes.create")
        .named_action("update", "notes.update")
        .named_action("delete", "notes.delete")
        .text_fields(["id", "owner_id", "title", "deleted"])
        .soft_delete("deleted")
}

fn runtime(soft: bool) -> (AdminRuntime<PermissionPolicy>, Arc<MemoryNotesStore>) {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert_with_attrs("n1", "alice", "A", false, &[("deleted", "false")]);
    store.insert_with_attrs("n2", "alice", "B", false, &[("deleted", "false")]);
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    let resource = if soft {
        soft_resource()
    } else {
        AdminResourceSpec::new("notes", "notes.access")
            .named_action("delete", "notes.delete")
            .text_fields(["id", "owner_id", "title"])
    };
    rt.register(resource, store.clone()).expect("register");
    (rt, store)
}

fn admin() -> AdminPrincipal {
    AdminPrincipal::new(
        "alice",
        [
            "notes.access",
            "notes.create",
            "notes.update",
            "notes.delete",
        ],
    )
    .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"))
}

#[tokio::test]
async fn delete_hides_row_and_recycle_lists_it() {
    let (rt, _) = runtime(true);
    rt.delete(&admin(), "notes", &forge_admin_runtime::RecordId::new("n1"))
        .await
        .expect("soft delete");

    let live = rt
        .list(&admin(), UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(live.total, 1);
    assert_eq!(live.items[0].id.0, "n2");
    assert!(rt
        .view(&admin(), "notes", &forge_admin_runtime::RecordId::new("n1"))
        .await
        .expect("view")
        .is_none());

    let bin = rt
        .list_deleted(&admin(), UserQuery::new("notes"))
        .await
        .expect("recycle");
    assert_eq!(bin.total, 1);
    assert_eq!(bin.items[0].id.0, "n1");
}

#[tokio::test]
async fn restore_and_purge() {
    let (rt, store) = runtime(true);
    let id = forge_admin_runtime::RecordId::new("n1");
    rt.delete(&admin(), "notes", &id).await.expect("delete");
    rt.restore(&admin(), "notes", &id).await.expect("restore");
    assert_eq!(
        rt.list(&admin(), UserQuery::new("notes"))
            .await
            .expect("list")
            .total,
        2
    );
    assert_eq!(
        rt.list_deleted(&admin(), UserQuery::new("notes"))
            .await
            .expect("recycle")
            .total,
        0
    );

    rt.delete(&admin(), "notes", &id)
        .await
        .expect("delete again");
    rt.purge(&admin(), "notes", &id).await.expect("purge");
    assert!(store.find(&id).await.expect("find").is_none());
}

#[tokio::test]
async fn deleted_rows_are_not_editable() {
    let (rt, _) = runtime(true);
    let id = forge_admin_runtime::RecordId::new("n1");
    rt.delete(&admin(), "notes", &id).await.expect("delete");
    let err = rt
        .patch(&admin(), "notes", &id, serde_json::json!({ "title": "Z" }))
        .await
        .expect_err("deleted row must be immutable");
    assert!(matches!(err, AdminError::RecordNotFound));
    let err = rt
        .delete(&admin(), "notes", &id)
        .await
        .expect_err("double delete");
    assert!(matches!(err, AdminError::RecordNotFound));
}

#[tokio::test]
async fn clients_cannot_set_or_clear_the_flag() {
    let (rt, store) = runtime(true);
    let n9 = forge_admin_runtime::RecordId::new("n9");
    let created = rt
        .create(
            &admin(),
            "notes",
            forge_admin_runtime::Record {
                id: n9.clone(),
                data: serde_json::json!({ "id": "n9", "title": "X", "deleted": true }),
            },
        )
        .await
        .expect("create");
    assert_eq!(created.data["deleted"], serde_json::json!(false));

    rt.delete(&admin(), "notes", &n9).await.expect("delete");
    rt.patch(
        &admin(),
        "notes",
        &n9,
        serde_json::json!({ "deleted": false }),
    )
    .await
    .expect_err("deleted rows stay immutable");

    let raw = store.find(&n9).await.expect("find").expect("row");
    assert_eq!(raw.data["deleted"], serde_json::json!(true));
}

#[tokio::test]
async fn recycle_rejects_hard_delete_resources() {
    let (rt, _) = runtime(false);
    let err = rt
        .list_deleted(&admin(), UserQuery::new("notes"))
        .await
        .expect_err("no soft delete");
    assert!(matches!(err, AdminError::Message(_)));
    let err = rt
        .restore(&admin(), "notes", &forge_admin_runtime::RecordId::new("n1"))
        .await
        .expect_err("no soft delete");
    assert!(matches!(err, AdminError::Message(_)));
}
