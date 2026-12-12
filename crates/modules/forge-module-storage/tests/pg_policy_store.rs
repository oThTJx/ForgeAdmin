#![cfg(feature = "postgres")]

//! Postgres policy-store cases are `#[ignore]` without a live DB. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-module-storage --features postgres --test pg_policy_store -- --ignored`

use forge_data_postgres::PgDatabase;
use forge_module_storage::{
    BoundaryDraft, PgUploadPolicyStore, PolicyStoreError, UploadPolicyStore,
};

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
}

async fn open_store() -> PgUploadPolicyStore {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgUploadPolicyStore::new(db);
    // Prefer migration-applied schema; seed is idempotent for empty baselines.
    let _ = store.ensure_schema().await;
    store.ensure_seeded().await.expect("policy seed");
    store
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_seeded_policy_settings_roundtrip() {
    let store = open_store().await;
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
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_stale_boundary_revision_returns_conflict_without_mutation() {
    let store = open_store().await;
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
