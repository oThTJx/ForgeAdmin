use forge_admin_runtime::{
    AdminError, AdminPrincipal, AdminRuntime, MemoryNotesStore, PermissionPolicy, Record, RecordId,
    ResourceDefinition, UserQuery,
};
use std::sync::Arc;

fn versioned() -> ResourceDefinition {
    ResourceDefinition::new("notes", "notes.access")
        .action("create", "notes.create")
        .action("update", "notes.update")
        .fields(["id", "owner_id", "title", "version"])
        .optimistic_lock("version")
}

fn runtime() -> AdminRuntime<PermissionPolicy> {
    let store = Arc::new(MemoryNotesStore::new());
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    rt.register(versioned().into_admin_spec(), store)
        .expect("register");
    rt
}

fn admin() -> AdminPrincipal {
    AdminPrincipal::new(
        "alice",
        [
            "notes.access",
            "notes.scope.all",
            "notes.create",
            "notes.update",
        ],
    )
}

async fn create(rt: &AdminRuntime<PermissionPolicy>, id: &str) -> serde_json::Value {
    let created = rt
        .create(
            &admin(),
            "notes",
            Record {
                id: RecordId::new(id),
                data: serde_json::json!({ "id": id, "title": "A", "version": 99 }),
            },
        )
        .await
        .expect("create");
    created.data
}

#[tokio::test]
async fn create_starts_at_version_one() {
    let rt = runtime();
    let data = create(&rt, "n1").await;
    assert_eq!(data["version"], 1);
}

#[tokio::test]
async fn update_increments_and_rejects_stale_version() {
    let rt = runtime();
    let _ = create(&rt, "n1").await;

    let updated = rt
        .update(
            &admin(),
            "notes",
            Record {
                id: RecordId::new("n1"),
                data: serde_json::json!({ "id": "n1", "title": "B", "version": 1 }),
            },
        )
        .await
        .expect("update with current version");
    assert_eq!(updated.data["version"], 2);
    assert_eq!(updated.data["title"], "B");

    let stale = rt
        .update(
            &admin(),
            "notes",
            Record {
                id: RecordId::new("n1"),
                data: serde_json::json!({ "id": "n1", "title": "C", "version": 1 }),
            },
        )
        .await
        .expect_err("stale version must conflict");
    assert!(matches!(stale, AdminError::Conflict(_)));
}

#[tokio::test]
async fn update_requires_version_or_if_match() {
    let rt = runtime();
    let _ = create(&rt, "n1").await;

    let missing = rt
        .update(
            &admin(),
            "notes",
            Record {
                id: RecordId::new("n1"),
                data: serde_json::json!({ "id": "n1", "title": "B" }),
            },
        )
        .await
        .expect_err("version required");
    assert!(matches!(missing, AdminError::Conflict(_)));

    let guarded = rt
        .update_guarded(
            &admin(),
            "notes",
            Record {
                id: RecordId::new("n1"),
                data: serde_json::json!({ "id": "n1", "title": "D" }),
            },
            Some(1),
        )
        .await
        .expect("If-Match version");
    assert_eq!(guarded.data["version"], 2);
}

#[tokio::test]
async fn patch_is_version_checked_too() {
    let rt = runtime();
    let _ = create(&rt, "n1").await;
    let id = RecordId::new("n1");

    let updated = rt
        .patch(
            &admin(),
            "notes",
            &id,
            serde_json::json!({ "title": "P", "version": 1 }),
        )
        .await
        .expect("patch");
    assert_eq!(updated.data["version"], 2);

    let stale = rt
        .patch(
            &admin(),
            "notes",
            &id,
            serde_json::json!({ "title": "Q", "version": 1 }),
        )
        .await
        .expect_err("stale patch");
    assert!(matches!(stale, AdminError::Conflict(_)));

    let by_header = rt
        .patch_guarded(
            &admin(),
            "notes",
            &id,
            serde_json::json!({ "title": "R" }),
            Some(2),
        )
        .await
        .expect("If-Match patch");
    assert_eq!(by_header.data["version"], 3);
}

#[tokio::test]
async fn unversioned_resources_are_unaffected() {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "alice", "A", false);
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    rt.register(forge_admin_runtime::notes_resource(), store)
        .expect("register");

    let updated = rt
        .update(
            &admin(),
            "notes",
            Record {
                id: RecordId::new("n1"),
                data: serde_json::json!({ "id": "n1", "title": "B" }),
            },
        )
        .await
        .expect("plain update");
    assert_eq!(updated.data["title"], "B");
    let page = rt
        .list(&admin(), UserQuery::new("notes"))
        .await
        .expect("list");
    assert_eq!(page.total, 1);
}
