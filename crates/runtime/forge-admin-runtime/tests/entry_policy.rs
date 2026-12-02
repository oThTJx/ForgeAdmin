//! ADR-010   Identity.entry gates resource access.

use forge_admin_runtime::{
    notes_resource, AdminError, AdminPrincipal, AdminRuntime, MemoryNotesStore, PermissionPolicy,
    UserQuery,
};
use std::sync::Arc;

fn runtime_with_entries() -> AdminRuntime<PermissionPolicy> {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "note", false);
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    rt.register(notes_resource().entries(["console-a", "admin"]), store)
        .expect("register");
    rt
}

#[tokio::test]
async fn matching_entry_allows_list() {
    let rt = runtime_with_entries();
    let alice = AdminPrincipal::new("alice", ["notes.access"]).with_entry("console-a");
    let page = rt
        .list(&alice, UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.items.len(), 1);
}

#[tokio::test]
async fn wrong_or_missing_entry_denied() {
    let rt = runtime_with_entries();
    let missing = AdminPrincipal::new("alice", ["notes.access"]);
    let err = rt
        .list(&missing, UserQuery::new("notes"))
        .await
        .expect_err("no entry");
    assert_eq!(err, AdminError::Forbidden("entry_denied"));

    let wrong = AdminPrincipal::new("alice", ["notes.access"]).with_entry("partner");
    let err = rt
        .list(&wrong, UserQuery::new("notes"))
        .await
        .expect_err("wrong entry");
    assert_eq!(err, AdminError::Forbidden("entry_denied"));
}

#[tokio::test]
async fn policy_require_entries_applies_globally() {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "note", false);
    let mut rt = AdminRuntime::new(PermissionPolicy::new().require_entries(["ops-portal"]));
    rt.register(notes_resource(), store).expect("register");

    let ok = AdminPrincipal::new("alice", ["notes.access"]).with_entry("ops-portal");
    assert!(rt.list(&ok, UserQuery::new("notes"),).await.is_ok());

    let bad = AdminPrincipal::new("alice", ["notes.access"]).with_entry("console-a");
    let err = rt
        .list(&bad, UserQuery::new("notes"))
        .await
        .expect_err("policy entry");
    assert_eq!(err, AdminError::Forbidden("entry_denied"));
}
