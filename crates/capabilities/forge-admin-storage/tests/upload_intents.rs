//! Upload-intent metadata store coverage (Plan 06 Task 2).
//!
//! Postgres cases soft-skip without `FORGE_DATABASE_URL` when built with `--features postgres`.

use forge_admin_storage::{
    FileRecord, FileStore, FileUploadIntent, MemoryFileStore, sha256_hex,
};

fn sample_intent(id: &str, owner: &str) -> FileUploadIntent {
    FileUploadIntent {
        id: id.into(),
        object_key: format!("uploads/{id}.png"),
        filename: "photo.png".into(),
        content_type: "image/png".into(),
        expected_size: 12,
        uploaded_by: owner.into(),
        expires_at_unix: 4_000_000_000,
        completed_at_unix: None,
    }
}

fn sample_record(id: &str, owner: &str, key: &str) -> FileRecord {
    FileRecord {
        id: id.into(),
        name: "photo.png".into(),
        stored_name: key.into(),
        size: 12,
        content_type: Some("image/png".into()),
        sha256: sha256_hex(b"hello-world!"),
        uploaded_by: Some(owner.into()),
        created_at_unix: 1_700_000_000,
    }
}

#[tokio::test]
async fn memory_create_get_preserves_ownership_fields() {
    let store = MemoryFileStore::new();
    let intent = sample_intent("intent-1", "alice");
    store
        .create_upload_intent(intent.clone())
        .await
        .expect("create");
    let got = store
        .get_upload_intent("intent-1".into())
        .await
        .expect("get")
        .expect("present");
    assert_eq!(got.id, intent.id);
    assert_eq!(got.object_key, intent.object_key);
    assert_eq!(got.filename, intent.filename);
    assert_eq!(got.content_type, intent.content_type);
    assert_eq!(got.expected_size, intent.expected_size);
    assert_eq!(got.uploaded_by, "alice");
    assert_eq!(got.expires_at_unix, intent.expires_at_unix);
    assert!(got.completed_at_unix.is_none());
}

#[tokio::test]
async fn memory_complete_is_one_time() {
    let store = MemoryFileStore::new();
    let intent = sample_intent("intent-2", "bob");
    store
        .create_upload_intent(intent.clone())
        .await
        .expect("create");
    let record = sample_record("file-2", "bob", &intent.object_key);
    store
        .complete_upload_intent("intent-2".into(), record.clone())
        .await
        .expect("complete");
    let done = store
        .get_upload_intent("intent-2".into())
        .await
        .unwrap()
        .unwrap();
    assert!(done.completed_at_unix.is_some());
    assert_eq!(
        store.get("file-2".into()).await.unwrap().unwrap().stored_name,
        intent.object_key
    );
    let err = store
        .complete_upload_intent("intent-2".into(), record)
        .await
        .expect_err("already completed");
    assert!(
        err.to_lowercase().contains("already") || err.to_lowercase().contains("completed"),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn memory_missing_intent_fails() {
    let store = MemoryFileStore::new();
    let err = store
        .complete_upload_intent(
            "missing".into(),
            sample_record("file-x", "carol", "uploads/x.png"),
        )
        .await
        .expect_err("missing");
    assert!(
        err.to_lowercase().contains("not found") || err.to_lowercase().contains("missing"),
        "unexpected error: {err}"
    );
    assert!(store.get("file-x".into()).await.unwrap().is_none());
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use forge_admin_storage::PgFileStore;
    use forge_data_postgres::PgDatabase;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_suffix() -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("{ms}-{n}")
    }

    async fn open_store() -> Option<PgFileStore> {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
            return None;
        };
        if url.trim().is_empty() {
            eprintln!("FORGE_DATABASE_URL empty — explicit Postgres skip");
            return None;
        }
        let db = PgDatabase::connect(&url).await.expect("connect");
        let store = PgFileStore::new(db);
        store.ensure_schema().await.expect("schema");
        Some(store)
    }

    #[tokio::test]
    async fn pg_create_get_complete_roundtrip() {
        let Some(store) = open_store().await else {
            return;
        };
        let suffix = unique_suffix();
        let intent_id = format!("intent-{suffix}");
        let file_id = format!("file-{suffix}");
        let intent = sample_intent(&intent_id, "dave");
        store
            .create_upload_intent(intent.clone())
            .await
            .expect("create");
        let got = store
            .get_upload_intent(intent_id.clone())
            .await
            .unwrap()
            .expect("intent");
        assert_eq!(got.uploaded_by, "dave");
        assert!(got.completed_at_unix.is_none());

        store
            .complete_upload_intent(intent_id.clone(), sample_record(&file_id, "dave", &intent.object_key))
            .await
            .expect("complete");
        let done = store.get_upload_intent(intent_id).await.unwrap().unwrap();
        assert!(done.completed_at_unix.is_some());
        assert!(store.get(file_id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn pg_complete_rolls_back_when_file_insert_conflicts() {
        let Some(store) = open_store().await else {
            return;
        };
        let suffix = unique_suffix();
        let intent_id = format!("intent-conflict-{suffix}");
        let file_id = format!("file-conflict-{suffix}");
        let intent = sample_intent(&intent_id, "erin");
        store
            .create_upload_intent(intent.clone())
            .await
            .expect("create");

        // Pre-seed a conflicting forge_files primary key.
        store
            .insert(sample_record(&file_id, "other", "uploads/other.png"))
            .await
            .expect("preinsert");

        let err = store
            .complete_upload_intent(
                intent_id.clone(),
                sample_record(&file_id, "erin", &intent.object_key),
            )
            .await
            .expect_err("conflict");
        assert!(!err.is_empty(), "expected conflict error");

        let pending = store
            .get_upload_intent(intent_id)
            .await
            .unwrap()
            .expect("intent still present");
        assert!(
            pending.completed_at_unix.is_none(),
            "intent must stay incomplete after rolled-back complete"
        );
        let existing = store.get(file_id).await.unwrap().unwrap();
        assert_eq!(existing.stored_name, "uploads/other.png");
        assert_eq!(existing.uploaded_by.as_deref(), Some("other"));
    }
}
