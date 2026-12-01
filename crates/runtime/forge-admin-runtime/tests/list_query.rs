use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, MemoryNotesStore, PermissionPolicy, UserQuery,
};
use std::sync::Arc;

fn seeded() -> AdminRuntime<PermissionPolicy> {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "Alpha", false);
    store.insert("n2", "alice", "Beta", false);
    store.insert("n3", "alice", "Gamma", false);
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    // scope.all so list sees all alice-owned... actually OwnerOnly for alice sees all three.
    rt.register(notes_resource(), store).expect("register");
    // Give scope.all to simplify.
    rt
}

#[tokio::test]
async fn limit_offset_and_sort() {
    let rt = seeded();
    let alice = AdminPrincipal::new("alice", ["notes.access", "notes.scope.all"]);

    let page = rt
        .list(
            &alice,
            UserQuery {
                resource_id: "notes".into(),
                limit: Some(2),
                offset: Some(0),
                sort: Some("title".into()),
                sort_desc: false,
                ..Default::default()
            },
        )
        .await
        .expect("list");
    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].data["title"], "Alpha");
    assert_eq!(page.items[1].data["title"], "Beta");

    let page2 = rt
        .list(
            &alice,
            UserQuery {
                resource_id: "notes".into(),
                limit: Some(2),
                offset: Some(2),
                sort: Some("title".into()),
                sort_desc: false,
                ..Default::default()
            },
        )
        .await
        .expect("page2");
    assert_eq!(page2.total, 3);
    assert_eq!(page2.items.len(), 1);
    assert_eq!(page2.items[0].data["title"], "Gamma");
}

#[tokio::test]
async fn equality_filter() {
    let rt = seeded();
    let alice = AdminPrincipal::new("alice", ["notes.access", "notes.scope.all"]);
    let mut q = UserQuery::new("notes");
    q.filters.insert("title".into(), "Beta".into());
    let page = rt.list(&alice, q).await.expect("filter");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id.0, "n2");
}

#[tokio::test]
async fn substring_filter_is_case_insensitive() {
    let rt = seeded();
    let alice = AdminPrincipal::new("alice", ["notes.access", "notes.scope.all"]);
    let mut q = UserQuery::new("notes");
    q.like_filters.insert("title".into(), "ALP".into());
    let page = rt.list(&alice, q).await.expect("like");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id.0, "n1");
}
