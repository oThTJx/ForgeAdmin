//! P0 regression: field write ACL, PATCH preserve hidden, audit authorization.

use forge_admin_runtime::{
    notes_resource, AdminError, AdminPrincipal, AdminRuntime, AuditEntry, AuditSink,
    MemoryAuditLog, MemoryNotesStore, Record, RecordId,
};
use serde_json::json;
use std::sync::Arc;

fn runtime_with_audit() -> AdminRuntime<forge_admin_runtime::PermissionPolicy> {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert_with_attrs("n1", "alice", "East", false, &[("site", "east")]);
    store.insert_with_attrs("n2", "bob", "West", false, &[("site", "west")]);
    // Seed a hidden score on west note as ops would.
    store.upsert_record(&Record {
        id: RecordId::new("n2"),
        data: json!({
            "id": "n2",
            "owner_id": "bob",
            "title": "West",
            "published": false,
            "internal_score": 888,
            "site": "west",
        }),
    });
    let mut runtime =
        AdminRuntime::new(forge_admin_runtime::PermissionPolicy::new().scope_by_attr("site"))
            .with_audit(MemoryAuditLog::shared());
    runtime.register(notes_resource(), store).expect("register");
    runtime
}

#[tokio::test]
async fn create_rejects_field_without_permission() {
    let runtime = runtime_with_audit();
    let alice = AdminPrincipal::new(
        "alice",
        [
            "notes.access",
            "notes.create",
            "notes.update",
            "notes.delete",
        ],
    )
    .with_attrs(forge_kernel::core::AttrMap::new().set("site", "east"));

    let err = runtime
        .create(
            &alice,
            "notes",
            Record {
                id: RecordId::new("n-x"),
                data: json!({
                    "id": "n-x",
                    "owner_id": "alice",
                    "title": "nope",
                    "published": false,
                    "site": "east",
                    "internal_score": 999,
                }),
            },
        )
        .await
        .expect_err("mass assignment");
    assert_eq!(err, AdminError::Forbidden("field_denied"));
}

#[tokio::test]
async fn patch_preserves_hidden_field() {
    let runtime = runtime_with_audit();
    let ops = AdminPrincipal::new(
        "ops",
        ["notes.access", "notes.update", "notes.field.internal_score"],
    )
    .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"));
    // Ensure score is 42 via ops
    runtime
        .patch(
            &ops,
            "notes",
            &RecordId::new("n2"),
            json!({ "internal_score": 42 }),
        )
        .await
        .expect("ops patch score");

    let alice = AdminPrincipal::new("alice", ["notes.access", "notes.update"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("site", "west"));
    // Alice can update west? scope_by_attr site=west   give her west attrs
    runtime
        .patch(
            &alice,
            "notes",
            &RecordId::new("n2"),
            json!({ "title": "West renamed" }),
        )
        .await
        .expect("alice patch title");

    let again = runtime
        .view(&ops, "notes", &RecordId::new("n2"))
        .await
        .expect("view")
        .expect("row");
    assert_eq!(again.data["title"], json!("West renamed"));
    assert_eq!(again.data["internal_score"], json!(42));
}

#[tokio::test]
async fn audit_requires_permission_and_scopes() {
    let runtime = runtime_with_audit();
    let ops = AdminPrincipal::new(
        "ops",
        [
            "notes.access",
            "notes.update",
            "notes.field.internal_score",
            "audit.read",
        ],
    )
    .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"));
    runtime
        .patch(
            &ops,
            "notes",
            &RecordId::new("n2"),
            json!({ "internal_score": 888 }),
        )
        .await
        .expect("ops write");

    let alice = AdminPrincipal::new("alice", ["notes.access"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("site", "east"));
    let err = runtime
        .list_audit_authorized(&alice, 50)
        .await
        .expect_err("no audit.read");
    assert_eq!(err, AdminError::Forbidden("audit_read_denied"));

    let alice_audit = AdminPrincipal::new("alice", ["notes.access", "audit.read"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("site", "east"));
    let entries = runtime
        .list_audit_authorized(&alice_audit, 50)
        .await
        .expect("authorized");
    // West record is out of alice's site scope   must not appear.
    assert!(
        entries.iter().all(|e| e.record_id.as_deref() != Some("n2")),
        "alice must not see west audit rows: {entries:?}"
    );

    let ops_entries = runtime
        .list_audit_authorized(&ops, 50)
        .await
        .expect("ops audit");
    let west = ops_entries
        .iter()
        .find(|e| e.record_id.as_deref() == Some("n2"))
        .expect("ops sees west");
    assert_eq!(
        west.after.as_ref().and_then(|v| v.get("internal_score")),
        Some(&json!(888))
    );
}

#[tokio::test]
async fn audit_projects_hidden_fields_for_reader() {
    let runtime = runtime_with_audit();
    let ops = AdminPrincipal::new(
        "ops",
        [
            "notes.access",
            "notes.update",
            "notes.field.internal_score",
            "audit.read",
        ],
    )
    .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"));
    runtime
        .patch(
            &ops,
            "notes",
            &RecordId::new("n1"),
            json!({ "internal_score": 7, "title": "East" }),
        )
        .await
        .expect("ops");

    // Bob has west site but can access n1? No   east. Use alice on east with audit.read
    // but without field permission   should see the row with score stripped.
    let alice = AdminPrincipal::new("alice", ["notes.access", "audit.read"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"));
    let entries = runtime
        .list_audit_authorized(&alice, 50)
        .await
        .expect("list");
    let hit = entries
        .iter()
        .find(|e| e.record_id.as_deref() == Some("n1"))
        .expect("n1 audit");
    assert!(
        hit.after
            .as_ref()
            .and_then(|v| v.get("internal_score"))
            .is_none(),
        "internal_score must be projected away: {:?}",
        hit.after
    );
    assert!(hit.after.as_ref().and_then(|v| v.get("title")).is_some());
}

#[tokio::test]
async fn audit_pages_authorized_resources_without_scanning_recent_denials() {
    let audit = MemoryAuditLog::shared();
    for i in 0..100 {
        audit
            .append(AuditEntry::new(
                Some("ops".into()),
                "notes",
                Some("n1".into()),
                "update",
                None,
                Some(json!({
                    "id": "n1",
                    "owner_id": "alice",
                    "title": format!("note {i}"),
                    "site": "east"
                })),
            ))
            .await
            .expect("append notes audit");
    }
    for i in 0..10_000 {
        audit
            .append(AuditEntry::new(
                Some("ops".into()),
                "system.users",
                Some(format!("u{i}")),
                "update",
                None,
                Some(json!({ "id": format!("u{i}") })),
            ))
            .await
            .expect("append denied audit");
    }

    let mut runtime =
        AdminRuntime::new(forge_admin_runtime::PermissionPolicy::new().scope_by_attr("site"))
            .with_audit(audit);
    runtime
        .register(notes_resource(), Arc::new(MemoryNotesStore::new()))
        .expect("register");
    let alice = AdminPrincipal::new("alice", ["notes.access", "audit.read"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("site", "east"));

    let (page, total) = runtime
        .list_audit_authorized_page(&alice, 0, 50, 500)
        .await
        .expect("audit page");

    assert_eq!(total, 100);
    assert_eq!(page.len(), 50);
    assert!(page.iter().all(|entry| entry.resource_id == "notes"));
}
