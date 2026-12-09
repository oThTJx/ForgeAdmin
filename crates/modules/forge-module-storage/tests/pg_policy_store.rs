#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_module_storage::{
    BoundaryDraft, PgUploadPolicyStore, PolicyStoreError, UploadPolicyStore,
};

async fn open_store() -> Option<PgUploadPolicyStore> {
    let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
        eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
        return None;
    };
    if url.trim().is_empty() {
        eprintln!("FORGE_DATABASE_URL empty — explicit Postgres skip");
        return None;
    }
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgUploadPolicyStore::new(db);
    store.ensure_schema().await.expect("policy schema");
    Some(store)
}

#[tokio::test]
async fn pg_seeded_policy_settings_roundtrip() {
    let Some(store) = open_store().await else {
        return;
    };
    let boundary = store.get_boundary().await.unwrap();
    assert!(boundary.max_file_bytes > 0);
    assert!(boundary
        .allowed_formats
        .iter()
        .any(|format| { format.descriptor().extensions.contains(&"png") }));

    let policies = store.list_policies().await.unwrap();
    for key in ["default", "image", "avatar", "document"] {
        assert!(policies.iter().any(|policy| policy.key == key), "{key}");
    }
}

#[tokio::test]
async fn pg_stale_boundary_revision_returns_conflict_without_mutation() {
    let Some(store) = open_store().await else {
        return;
    };
    let before = store.get_boundary().await.unwrap();
    let mut draft: BoundaryDraft = before.clone().into();
    draft.max_file_bytes = before.max_file_bytes.saturating_sub(1).max(1);

    let err = store
        .update_boundary(before.revision + 1, draft, "admin".into())
        .await
        .unwrap_err();

    assert!(matches!(err, PolicyStoreError::RevisionConflict { .. }));
    assert_eq!(store.get_boundary().await.unwrap(), before);
}
