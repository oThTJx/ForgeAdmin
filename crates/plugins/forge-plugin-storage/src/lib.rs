//! File storage plugin: metadata-backed uploads with size/type limits,
//! owner scoping, and download. Bytes live under `FORGE_STORAGE_DIR`.

mod routes;
mod store;

#[cfg(feature = "postgres")]
mod pg_store;

pub use routes::{routes, SharedStorage};
pub use store::{
    guess_content_type, sha256_hex, validate_upload, FileFuture, FileRecord, FileResult, FileStore,
    MemoryFileStore, StorageConfig, StorageState,
};

#[cfg(feature = "postgres")]
pub use pg_store::{PgFileStore, SCHEMA_SQL as PG_FILES_SCHEMA_SQL};

use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_plugin_api::{i18n_map, merge_admin_bag, MenuSeed};
use std::future::Future;
use std::pin::Pin;

pub const PLUGIN_ID: &str = "forge.plugin.storage";

pub struct StoragePlugin;

impl Module for StoragePlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        merge_admin_bag(registrar, |bag| {
            bag.push_permissions([
                "storage.access",
                "storage.access.all",
                "storage.upload",
                "storage.delete",
            ]);
            // Top-level, plugin-owned menu: do not reuse a shared "ops" directory id.
            bag.push_menus([MenuSeed {
                id: "ops.files".into(),
                parent_id: None,
                title: "文件存储".into(),
                title_i18n: i18n_map("文件存储", "Files"),
                path: Some("/ops/files".into()),
                component_key: Some("ops.files".into()),
                permission: Some("storage.access".into()),
                menu_type: "menu".into(),
                sort: 31,
                plugin_id: PLUGIN_ID.into(),
            }]);
            bag.merge_router(routes());
        })
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}
