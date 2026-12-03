//! Object + file metadata storage state.

use crate::config::AppConfig;
use forge_data_postgres::PgDatabase;
use forge_module_storage::{PgFileStore, SharedStorage, StorageState};
use std::sync::Arc;

pub async fn build(config: &AppConfig, db: &PgDatabase) -> Result<SharedStorage, String> {
    let file_store = Arc::new(PgFileStore::new(db.clone()));
    let objects = crate::config::build_object_store(config).await?;
    Ok(Arc::new(StorageState::new(
        config.storage.clone(),
        file_store,
        objects,
    )))
}
