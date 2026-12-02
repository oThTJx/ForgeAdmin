use forge_admin_runtime::{AdminResourceSpec, 
    AdminError, AdminPrincipal, AdminRuntime, MemoryNotesStore, PermissionPolicy,
    ResourceDataProvider, UserQuery, BATCH_LIMIT};
use std::sync::Arc;

fn soft_resource() -> AdminResourceSpec {
    AdminResourceSpec::new("notes", "notes.access")
        .named_action("delete", "notes.delete")
        .text_fields(["id", "owner_id", "title", "deleted"])
        .soft_delete("deleted")
}

fn runtime(soft: bool) -> (AdminRuntime<PermissionPolicy>, Arc<MemoryNotesStore>) {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert_with_attrs("n1", "alice", "A", false, &[("deleted", "false")]);
    store.insert_with_attrs("n2", "alice", "B", false, &[("deleted", "false")]);
    store.insert_with_attrs("n3", "alice", "C", false, &[("deleted", "false")]);
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    let resource = if soft {
        soft_resource()
    } else {
        AdminResourceSpec::new("notes", "notes.access")
            .named_action("delete", "notes.delete")
            .text_fields(["id", "owner_id", "title"])
            
    };
    rt.register(resource, store.clone())
        .expect("register");
    (rt, store)
}

fn admin() -> AdminPrincipal {
    AdminPrincipal::new("alice", ["notes.access", "notes.scope.all", "notes.delete"])
}

#[tokio::test]
async fn soft_delete_many_reports_per_row_failures() {
    let (rt, _) = runtime(true);
    let ids = vec!["n1".to_string(), "missing".to_string(), "n2".to_string()];
    let (deleted, failed) = rt
        .delete_many(&admin(), "notes", &ids)
        .await
        .expect("batch");
    assert_eq!(deleted, 2);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, "missing");

    assert_eq!(
        rt.list(&admin(), UserQuery::new("notes"))
            .await
            .expect("list")
            .total,
        1
    );
    assert_eq!(
        rt.list_deleted(&admin(), UserQuery::new("notes"))
            .await
            .expect("recycle")
            .total,
        2
    );
}

#[tokio::test]
async fn hard_delete_many_removes_rows() {
    let (rt, store) = runtime(false);
    let ids = vec!["n1".to_string(), "n3".to_string()];
    let (deleted, failed) = rt
        .delete_many(&admin(), "notes", &ids)
        .await
        .expect("batch");
    assert_eq!(deleted, 2);
    assert!(failed.is_empty());
    let n1 = forge_admin_runtime::RecordId::new("n1");
    assert!(store.find(&n1).await.expect("find").is_none());
}

#[tokio::test]
async fn unauthorized_rows_fail_without_aborting() {
    let (rt, _) = runtime(true);
    let readonly = AdminPrincipal::new("bob", ["notes.access", "notes.scope.all"]);
    let ids = vec!["n1".to_string(), "n2".to_string()];
    let (deleted, failed) = rt
        .delete_many(&readonly, "notes", &ids)
        .await
        .expect("batch");
    assert_eq!(deleted, 0);
    assert_eq!(failed.len(), 2);
    assert!(failed[0].1.contains("forbidden"));
}

#[tokio::test]
async fn batch_bounds_are_enforced() {
    let (rt, _) = runtime(true);
    let err = rt
        .delete_many(&admin(), "notes", &[])
        .await
        .expect_err("empty");
    assert!(matches!(err, AdminError::Message(_)));

    let ids: Vec<String> = (0..=BATCH_LIMIT).map(|i| format!("x{i}")).collect();
    let err = rt
        .delete_many(&admin(), "notes", &ids)
        .await
        .expect_err("too many");
    assert!(matches!(err, AdminError::Message(_)));
}
