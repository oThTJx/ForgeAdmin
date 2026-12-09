//! Object + file metadata storage state.

use crate::config::AppConfig;
use forge_data_postgres::PgDatabase;
use forge_module_storage::{PgFileStore, SharedStorage, StorageState};
use forge_storage::ObjectStoreRegistry;
use std::sync::Arc;

pub async fn build(
    config: &AppConfig,
    db: &PgDatabase,
    registry: Arc<ObjectStoreRegistry>,
    upload_signing_key: Vec<u8>,
) -> Result<SharedStorage, String> {
    let file_store = Arc::new(PgFileStore::new(db.clone()));
    Ok(Arc::new(StorageState::new(
        config.storage.clone(),
        file_store,
        registry,
        upload_signing_key,
    )))
}
