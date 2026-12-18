//! File storage Module: metadata-backed direct uploads, provider/fingerprint
//! routing, streaming download, and local or S3/OSS-compatible bytes.

mod download;
mod format;
mod inspection;
mod jobs;
mod policy;
mod policy_routes;
mod policy_store;
mod reservation;
mod routes;
mod store;

#[cfg(feature = "postgres")]
mod pg_policy_store;

#[cfg(feature = "postgres")]
mod pg_store;

pub use format::{format_catalog, FileFormat, FormatDescriptor, FormatKind};
pub use inspection::{inspect_upload_stream, InspectedFile, InspectionError};
pub use jobs::{PurgeDeletedFilesJob, ReapUploadIntentsJob, PURGE_DELETED_JOB, REAP_INTENTS_JOB};
pub use policy::{
    resolve_upload_policy, seeded_upload_boundary, seeded_upload_policies, EffectiveUploadPolicy,
    PolicyValidationError, UploadBoundary, UploadPolicy, UploadPolicyOverrides, DEFAULT_POLICY_KEY,
};
pub use policy_store::{
    BoundaryDraft, CreateUploadPolicy, MemoryUploadPolicyStore, PolicyStoreError,
    PolicyStoreFuture, UploadPolicyDraft, UploadPolicyStore,
};
pub use reservation::{ReservedUpload, UploadIntentInput, UploadReservationError};
pub use routes::{
    protected_routes as storage_protected_routes, public_routes as storage_public_routes,
    SharedStorage, StorageHttpState,
};
pub use store::{
    sha256_hex, CompleteOutcome, FileDataScope, FileFuture, FileListQuery, FilePage, FileRecord, FileResult,
    FileStore, FileUploadIntent, MemoryFileStore, StorageConfig, StorageState, StoredFiles,
    UploadDelivery, UploadIntentPhase, UploadIntents,
};

#[cfg(feature = "postgres")]
pub use pg_policy_store::PgUploadPolicyStore;

#[cfg(feature = "postgres")]
pub use pg_store::PgFileStore;

use forge_admin_runtime::{button_seed, i18n_map, AdminResourceSpec, MenuSeed, MigrationFragment};
use forge_admin_runtime::MenuSurface;
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;

pub const MODULE_ID: &str = "forge.module.storage";

pub struct StorageModule;

const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        SCHEMA_BASELINE,
    )]
}

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID).module_kind(forge_kernel::module::ModuleKind::Platform)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("admin.storage")
        .requires("admin.system")
}

pub fn build() -> ModuleResult<std::sync::Arc<dyn ContributedModule>> {
    Ok(std::sync::Arc::new(StorageModule))
}

fn permission_codes() -> Vec<&'static str> {
    vec![
        "storage.access",
        "storage.access.all",
        "storage.upload",
        "storage.delete",
        "storage.policies.read",
        "storage.policies.manage",
    ]
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes().into_iter().map(str::to_string).collect()
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    let mut menus = vec![MenuSeed {
        id: "ops.files".into(),
        parent_id: Some("ops".into()),
        title: "文件存储".into(),
        title_i18n: i18n_map("文件存储", "Files"),
        path: Some("/ops/files".into()),
        component_key: Some("ops.files".into()),
        permission: Some("storage.access".into()),
        menu_type: "menu".into(),
            surface: Some(MenuSurface::Base),
        sort: 2,
        owner_id: owner.into(),
        icon: Some("ri:folder-3-line".into()),
        ..MenuSeed::default()
    }];
    menus.push(button_seed(
        "ops.files",
        "storage.access.all",
        "查看全部文件",
        "Read all files",
        1,
        owner,
            MenuSurface::Base,
        ));
    menus.push(button_seed(
        "ops.files",
        "storage.upload",
        "上传文件",
        "Upload file",
        2,
        owner,
            MenuSurface::Base,
        ));
    menus.push(button_seed(
        "ops.files",
        "storage.delete",
        "删除文件",
        "Delete file",
        3,
        owner,
            MenuSurface::Base,
        ));
    menus.push(button_seed(
        "ops.files",
        "storage.policies.read",
        "查看上传策略",
        "Read upload policies",
        4,
        owner,
            MenuSurface::Base,
        ));
    menus.push(button_seed(
        "ops.files",
        "storage.policies.manage",
        "管理上传策略",
        "Manage upload policies",
        5,
        owner,
            MenuSurface::Base,
        ));
    menus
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
        .field(AdminFieldSpec::int("created_at_unix").read_only())
        .field(AdminFieldSpec::text("format").read_only())
        .field(AdminFieldSpec::text("policy_key").read_only())
        .field(AdminFieldSpec::int("policy_revision").read_only())
        .field(AdminFieldSpec::int("image_width").read_only())
        .field(AdminFieldSpec::int("image_height").read_only())
        .field(AdminFieldSpec::int("image_pixels").read_only());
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
                "format".into(),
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
                "format".into(),
                "policy_key".into(),
                "policy_revision".into(),
                "image_width".into(),
                "image_height".into(),
                "image_pixels".into(),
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

impl ContributedModule for StorageModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        use forge_admin_runtime::{
            AdminResourceContribution, MenuContribution, MigrationContribution,
            PermissionContribution,
        };
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(contributed_menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            resources: AdminResourceContribution::from_resources(audit_resources()),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec!["/admin/files".into(), "/admin/storage.files".into()],
                }],
            },
            ..ModuleContributions::default()
        })
    }
}
