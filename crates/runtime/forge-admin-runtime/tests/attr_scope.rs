//! ADR-010   app-defined attr scope (not framework tenant/store types).

use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, MemoryNotesStore, PermissionPolicy, UserQuery,
};
use forge_kernel::core::AttrMap;
use std::sync::Arc;

fn runtime() -> AdminRuntime<PermissionPolicy> {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert_with_attrs("n-a", "u1", "Site A", false, &[("site", "a")]);
    store.insert_with_attrs("n-b", "u2", "Site B", false, &[("site", "b")]);
    store.insert_with_attrs("n-a2", "u3", "Site A again", false, &[("site", "a")]);
    let mut rt = AdminRuntime::new(PermissionPolicy::new().scope_by_attr("site"));
    rt.register(notes_resource(), store).expect("register");
    rt
}

#[tokio::test]
async fn attr_scope_filters_by_app_key() {
    let rt = runtime();
    let user =
        AdminPrincipal::new("alice", ["notes.access"]).with_attrs(AttrMap::new().set("site", "a"));
    let page = rt.list(&user, UserQuery::new("notes")).await.expect("list");
    let ids: Vec<_> = page.items.iter().map(|r| r.id.0.as_str()).collect();
    assert!(ids.contains(&"n-a"));
    assert!(ids.contains(&"n-a2"));
    assert!(!ids.contains(&"n-b"));
}

#[tokio::test]
async fn missing_scope_attr_falls_back_to_owner() {
    let rt = runtime();
    let user = AdminPrincipal::new("u1", ["notes.access"]);
    let page = rt.list(&user, UserQuery::new("notes")).await.expect("list");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id.0, "n-a");
}

#[tokio::test]
async fn scope_all_ignores_attrs() {
    let rt = runtime();
    let user = AdminPrincipal::new("ops", ["notes.access"])
        .with_attrs(AttrMap::new().set("site", "a").set("data_scope", "all"));
    let page = rt.list(&user, UserQuery::new("notes")).await.expect("list");
    assert_eq!(page.items.len(), 3);
}
