//! Object + file metadata storage state.

use crate::config::AppConfig;
use forge_data_postgres::PgDatabase;
use forge_module_storage::{PgFileStore, PgUploadPolicyStore, SharedStorage, StorageState};
use forge_storage::ObjectStoreRegistry;
use std::sync::Arc;

pub async fn build(
    config: &AppConfig,
    db: &PgDatabase,
    registry: Arc<ObjectStoreRegistry>,
    upload_signing_key: Vec<u8>,
) -> Result<SharedStorage, String> {
    let file_store = Arc::new(PgFileStore::new(db.clone()));
    // Heal DBs that applied an incomplete schema-baseline (missing files
    // tables). Idempotent CREATE IF NOT EXISTS.
    file_store
        .ensure_schema()
        .await
        .map_err(|error| format!("storage file schema: {error}"))?;

    let policy_store = Arc::new(PgUploadPolicyStore::new(db.clone()));
    // Heal DBs that applied an empty policy baseline without built-in seeds.
    // Idempotent ON CONFLICT DO NOTHING.
    policy_store
        .ensure_seeded()
        .await
        .map_err(|error| format!("storage policy seed: {error}"))?;

    Ok(Arc::new(StorageState::new(
        config.storage.clone(),
        file_store,
        policy_store,
        registry,
        upload_signing_key,
    )))
}
