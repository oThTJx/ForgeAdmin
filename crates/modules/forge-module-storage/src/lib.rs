//! File storage Module: metadata-backed uploads with size/type limits,
//! owner scoping, and download. Bytes live under `FORGE_STORAGE_DIR`.

mod routes;
mod store;

#[cfg(feature = "postgres")]
mod pg_store;

pub use routes::SharedStorage;
pub use store::{
    guess_content_type, sha256_hex, validate_upload, FileFuture, FileRecord, FileResult, FileStore,
    FileUploadIntent, MemoryFileStore, StorageConfig, StorageState,
};

#[cfg(feature = "postgres")]
pub use pg_store::{
    PgFileStore, SCHEMA_SQL as PG_FILES_SCHEMA_SQL,
    UPLOAD_INTENTS_SCHEMA_SQL as PG_UPLOAD_INTENTS_SCHEMA_SQL,
};

use forge_admin_runtime::{i18n_map, AdminResourceSpec, MenuSeed};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;

pub const MODULE_ID: &str = "forge.module.storage";

pub struct StorageModule;

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("admin.storage")
        .requires("admin.system")
}

forge_kernel::forge_module_registration!(MODULE_ID, catalog_descriptor, |_| Ok(
    std::sync::Arc::new(StorageModule) as std::sync::Arc<dyn Module>
));

fn permission_codes() -> Vec<&'static str> {
    vec![
        "storage.access",
        "storage.access.all",
        "storage.upload",
        "storage.delete",
    ]
}

fn menu_seeds() -> Vec<MenuSeed> {
    vec![MenuSeed {
        id: "ops.files".into(),
        parent_id: Some("ops".into()),
        title: "文件存储".into(),
        title_i18n: i18n_map("文件存储", "Files"),
        path: Some("/ops/files".into()),
        component_key: Some("ops.files".into()),
        permission: Some("storage.access".into()),
        menu_type: "menu".into(),
        sort: 2,
        owner_id: MODULE_ID.into(),
    }]
}

/// Resource specs for OpenAPI / schema export (also contributed via [`StorageModule::register`]).
fn audit_resources() -> Vec<AdminResourceSpec> {
    use forge_admin_runtime::{AdminActionSpec, AdminFieldSpec};
    use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};

    let mut files = AdminResourceSpec::new("storage.files", "storage.access")
        .owner(MODULE_ID)
        .action(AdminActionSpec::record("create").permission("storage.upload"))
        .action(AdminActionSpec::record("delete").permission("storage.delete"))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("name").required())
        .field(AdminFieldSpec::text("stored_name").read_only())
        .field(AdminFieldSpec::int("size").read_only())
        .field(AdminFieldSpec::text("content_type"))
        .field(AdminFieldSpec::text("sha256").read_only())
        .field(AdminFieldSpec::text("uploaded_by").read_only())
        .field(AdminFieldSpec::int("created_at_unix").read_only());
    files.views = ResourceViews {
        list: ViewSpec {
            kind: ViewKind::List,
            enabled: true,
            component_key: None,
            fields: vec![
                "id".into(),
                "name".into(),
                "size".into(),
                "content_type".into(),
                "uploaded_by".into(),
                "created_at_unix".into(),
            ],
            labels: None,
        },
        create: ViewSpec {
            kind: ViewKind::Create,
            enabled: true,
            component_key: None,
            fields: vec!["name".into(), "content_type".into()],
            labels: None,
        },
        edit: ViewSpec {
            kind: ViewKind::Edit,
            enabled: false,
            component_key: None,
            fields: Vec::new(),
            labels: None,
        },
        detail: ViewSpec {
            kind: ViewKind::Detail,
            enabled: true,
            component_key: None,
            fields: vec![
                "id".into(),
                "name".into(),
                "stored_name".into(),
                "size".into(),
                "content_type".into(),
                "sha256".into(),
                "uploaded_by".into(),
                "created_at_unix".into(),
            ],
            labels: None,
        },
    };
    vec![files]
}

impl Module for StorageModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        use forge_admin_runtime::{
            AdminResourceContribution, MenuContribution, MigrationContribution,
            PermissionContribution,
        };
        use forge_web::RouterContribution;

        registrar.contribute_merge(MigrationContribution::owner(MODULE_ID), |dst, src| {
            dst.merge(src)
        })?;
        registrar.contribute_merge(MenuContribution::from_seeds(menu_seeds()), |dst, src| {
            dst.merge(src)
        })?;
        registrar.contribute_merge(
            PermissionContribution::from_codes(permission_codes()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            AdminResourceContribution::from_resources(audit_resources()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            RouterContribution::from_router(routes::routes()),
            |dst, src| dst.merge(src),
        )?;
        Ok(())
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
