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

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_audit_archive_moves_old_rows_once() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    // A shared dev database may predate `data_scope`; run in a fresh one.
    use forge_data::{Executor, Statement};
    let name = format!("forge_archive_test_{}", uuid::Uuid::new_v4().simple());
    let (prefix, _) = url.rsplit_once('/').expect("database url");
    let admin = PgDatabase::connect(&url).await.expect("connect admin");
    admin
        .execute(Statement::new(format!("CREATE DATABASE {name}"), vec![]))
        .await
        .expect("create test database");
    let db = PgDatabase::connect(&format!("{prefix}/{name}"))
        .await
        .expect("connect test database");
    let audit = PgAuditLog::new(db.clone());
    audit.ensure_schema().await.expect("schema");

    let stamp = uuid::Uuid::new_v4();
    let mut entry = |id: String, at_unix: u64| AuditEntry {
        id,
        at_unix,
        actor_user_id: Some("archive-test".into()),
        resource_id: "forge_audit".into(),
        record_id: None,
        action: "archive.test".into(),
        before: None,
        after: None,
        data_scope: forge_admin_runtime::AuditDataScope::Deployment,
        tenant_id: None,
    };
    for i in 0..2u64 {
        audit
            .append(entry(format!("old-{stamp}-{i}"), 100))
            .await
            .expect("append old");
    }
    audit
        .append(entry(format!("new-{stamp}"), 10_000))
        .await
        .expect("append new");

    let moved = audit.archive_before(1_000).await.expect("archive");
    assert!(moved >= 2, "expected the old rows to move, moved {moved}");
    // Replaying the archive moves nothing.
    assert_eq!(audit.archive_before(1_000).await.expect("archive again"), 0);

    use sqlx::Row;
    let archived = sqlx::query("SELECT count(*) AS n FROM forge_audit_archive WHERE at_unix = 100")
        .fetch_one(db.pool())
        .await
        .expect("count archive")
        .get::<i64, _>("n");
    assert!(archived >= 2);
    let hot = sqlx::query("SELECT count(*) AS n FROM forge_audit WHERE at_unix = 100")
        .fetch_one(db.pool())
        .await
        .expect("count hot")
        .get::<i64, _>("n");
    assert_eq!(hot, 0, "hot rows must be deleted after archiving");
}
