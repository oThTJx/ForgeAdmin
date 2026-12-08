//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-admin-runtime --features postgres --test pg_audit_log -- --ignored`

#![cfg(feature = "postgres")]

use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, AuditEntry, AuditFilter, AuditSink,
    MemoryNotesStore, PgAuditLog, Record, RecordId,
};
use forge_data_postgres::PgDatabase;
use serde_json::json;
use std::sync::Arc;

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_audit_persists_writes() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let audit = Arc::new(PgAuditLog::new(db));
    audit.ensure_schema().await.expect("schema");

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
        ],
    );

    let id = format!("n_pg_{}", uuid::Uuid::new_v4());
    runtime
        .create(
            &bob,
            "notes",
            Record {
                id: RecordId::new(id.clone()),
                data: json!({
                    "id": id,
                    "owner_id": "bob",
                    "title": "pg-audit",
                    "published": false,
                }),
            },
        )
        .await
        .expect("create");

    let entries = runtime.list_audit(20).await;
    assert!(
        entries
            .iter()
            .any(|e| e.action == "create" && e.record_id.as_deref() == Some(id.as_str())),
        "expected create audit row, got {entries:?}"
    );
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_audit_filters_before_paging() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let audit = PgAuditLog::new(db);
    audit.ensure_schema().await.expect("schema");
    let resource_id = format!("perf.audit.{}", uuid::Uuid::new_v4());

    for i in 0..5 {
        audit
            .append(AuditEntry::new(
                Some("ops".into()),
                resource_id.clone(),
                Some(format!("r{i}")),
                "update",
                None,
                Some(json!({ "id": i })),
            ))
            .await
            .expect("append");
    }
    audit
        .append(AuditEntry::new(
            Some("ops".into()),
            resource_id.clone(),
            Some("other".into()),
            "delete",
            None,
            Some(json!({ "id": "other" })),
        ))
        .await
        .expect("append delete");

    let filter = AuditFilter {
        allowed_resource_ids: Some(vec![resource_id]),
        action: Some("update".into()),
        actor_user_id: Some("ops".into()),
        ..AuditFilter::default()
    };
    let (page, total) = audit.query_page(&filter, 0, 2).await.expect("query");

    assert_eq!(total, 5);
    assert_eq!(page.len(), 2);
    assert!(page.iter().all(|entry| entry.action == "update"));
}
