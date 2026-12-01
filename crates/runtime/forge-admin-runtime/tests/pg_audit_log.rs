//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-admin-runtime --features postgres --test pg_audit_log -- --ignored`

#![cfg(feature = "postgres")]

use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, MemoryNotesStore, PgAuditLog, Record, RecordId,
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
