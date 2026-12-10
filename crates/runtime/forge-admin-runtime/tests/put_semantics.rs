//! PUT replaces writable fields (and preserves denied/owner/scope columns);
//! PATCH merges without clearing.

use forge_admin_runtime::{
    notes_resource, AdminError, AdminPrincipal, AdminResourceSpec, AdminRuntime, MemoryJsonStore,
    MemoryNotesStore, PermissionPolicy, Record, RecordId,
};
use forge_contracts::admin::FieldSpec;
use serde_json::json;
use std::sync::Arc;

fn runtime() -> AdminRuntime<PermissionPolicy> {
    let store = Arc::new(MemoryNotesStore::new());
    store.upsert_record(&Record {
        id: RecordId::new("n1"),
        data: json!({
            "id": "n1",
            "owner_id": "alice",
            "title": "East",
            "published": false,
            "internal_score": 42,
            "site": "east",
        }),
    });
    let mut rt = AdminRuntime::new(PermissionPolicy::new().scope_by_attr("site"));
    rt.register(notes_resource(), store).expect("register");
    rt
}

fn editor() -> AdminPrincipal {
    AdminPrincipal::new(
        "editor",
        ["notes.access", "notes.update", "notes.field.internal_score"],
    )
    .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"))
}

#[tokio::test]
async fn put_clears_omitted_writable_fields() {
    let rt = runtime();
    let updated = rt
        .update(
            &editor(),
            "notes",
            Record {
                id: RecordId::new("n1"),
                data: json!({ "id": "n1", "title": "Replaced" }),
            },
        )
        .await
        .expect("put");

    assert_eq!(updated.data["title"], json!("Replaced"));
    // Writable and omitted -> cleared.
    assert_eq!(updated.data["internal_score"], json!(null));
    assert_eq!(updated.data["site"], json!(null));
    // Ownership is never cleared by a replace.
    assert_eq!(updated.data["owner_id"], json!("alice"));
}

#[tokio::test]
async fn put_preserves_fields_the_caller_cannot_write() {
    let rt = runtime();
    let alice = AdminPrincipal::new("alice", ["notes.access", "notes.update"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("site", "east"));

    rt.update(
        &alice,
        "notes",
        Record {
            id: RecordId::new("n1"),
            data: json!({ "id": "n1", "title": "Renamed" }),
        },
    )
    .await
    .expect("put");

    // Read back with a principal that can see the gated column.
    let stored = rt
        .view(&editor(), "notes", &RecordId::new("n1"))
        .await
        .expect("view")
        .expect("row");

    assert_eq!(stored.data["title"], json!("Renamed"));
    // Field-permission denied -> preserved, not wiped.
    assert_eq!(stored.data["internal_score"], json!(42));
    // Scope column (site=east) omitted -> preserved so the row stays in scope.
    assert_eq!(stored.data["site"], json!("east"));
    assert_eq!(stored.data["owner_id"], json!("alice"));
}

#[tokio::test]
async fn patch_merges_without_clearing() {
    let rt = runtime();
    let updated = rt
        .patch(
            &editor(),
            "notes",
            &RecordId::new("n1"),
            json!({ "title": "Patched" }),
        )
        .await
        .expect("patch");

    assert_eq!(updated.data["title"], json!("Patched"));
    assert_eq!(updated.data["internal_score"], json!(42));
    assert_eq!(updated.data["published"], json!(false));
    assert_eq!(updated.data["site"], json!("east"));
}

fn required_title_runtime() -> AdminRuntime<PermissionPolicy> {
    let store = Arc::new(MemoryJsonStore::new());
    store.insert_json(
        "r1",
        json!({
            "id": "r1",
            "owner_id": "alice",
            "title": "Present",
            "body": "ok",
        }),
    );
    let spec = AdminResourceSpec::new("docs", "docs.access")
        .named_action("create", "docs.create")
        .named_action("update", "docs.update")
        .field(FieldSpec::text("id").required())
        .field(FieldSpec::text("owner_id"))
        .field(FieldSpec::text("title").required())
        .field(FieldSpec::text("body"));
    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    rt.register(spec, store).expect("register");
    rt
}

#[tokio::test]
async fn put_rejects_omitted_required_writable_field() {
    let rt = required_title_runtime();
    let principal = AdminPrincipal::new("alice", ["docs.access", "docs.update"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"));
    let err = rt
        .update(
            &principal,
            "docs",
            Record {
                id: RecordId::new("r1"),
                // Omit required `title` so replace clears it to null.
                data: json!({ "id": "r1", "body": "only-body" }),
            },
        )
        .await
        .expect_err("omitted required title");
    match err {
        AdminError::Validation(issues) => {
            assert!(
                issues
                    .iter()
                    .any(|i| i.field == "title" && i.code == "required"),
                "{issues:?}"
            );
        }
        other => panic!("expected Validation, got {other}"),
    }
}
