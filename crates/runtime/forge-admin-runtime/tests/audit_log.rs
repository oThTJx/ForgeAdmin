use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, AuditEntry, MemoryAuditLog, MemoryNotesStore,
    Record, RecordId,
};
use serde_json::json;
use std::sync::Arc;

#[test]
fn audit_ids_are_unique_uuids() {
    let a = AuditEntry::new(
        None,
        "notes",
        Some("r1".to_string()),
        "create",
        None,
        Some(json!({})),
    );
    let b = AuditEntry::new(
        None,
        "notes",
        Some("r1".to_string()),
        "update",
        None,
        Some(json!({})),
    );
    assert_ne!(a.id, b.id);
    assert!(
        uuid::Uuid::parse_str(&a.id).is_ok(),
        "audit id must be a UUID, got {}",
        a.id
    );
}

#[tokio::test]
async fn writes_emit_audit_entries() {
    let audit = MemoryAuditLog::shared();
    let store = Arc::new(MemoryNotesStore::new());
    let mut runtime =
        AdminRuntime::new(forge_admin_runtime::PermissionPolicy::new()).with_audit(audit);
    runtime.register(notes_resource(), store).expect("register");

    let bob = AdminPrincipal::new(
        "bob",
        [
            "notes.access",
            "notes.create",
            "notes.update",
            "notes.delete",
            "notes.publish",
        ],
    );

    runtime
        .create(
            &bob,
            "notes",
            Record {
                id: RecordId::new("n9"),
                data: json!({
                    "id": "n9",
                    "owner_id": "bob",
                    "title": "audited",
                    "published": false,
                }),
            },
        )
        .await
        .expect("create");

    runtime
        .update(
            &bob,
            "notes",
            Record {
                id: RecordId::new("n9"),
                data: json!({
                    "id": "n9",
                    "owner_id": "bob",
                    "title": "renamed",
                    "published": false,
                }),
            },
        )
        .await
        .expect("update");

    runtime
        .run_action(&bob, "notes", "publish", &RecordId::new("n9"), |rec| {
            if let Some(obj) = rec.data.as_object_mut() {
                obj.insert("published".into(), json!(true));
            }
            Ok(())
        })
        .await
        .expect("publish");

    runtime
        .delete(&bob, "notes", &RecordId::new("n9"))
        .await
        .expect("delete");

    let entries = runtime.list_audit(10).await;
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].action, "delete");
    assert_eq!(entries[1].action, "publish");
    assert_eq!(entries[2].action, "update");
    assert_eq!(entries[3].action, "create");
    assert_eq!(entries[3].actor_user_id.as_deref(), Some("bob"));
    assert!(entries[2].before.is_some());
    assert!(entries[2].after.is_some());
}
