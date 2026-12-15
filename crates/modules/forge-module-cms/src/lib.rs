//! Content module: pages, banners and announcements.

pub mod content;
mod routes;

#[cfg(feature = "postgres")]
pub use content::PgContentStore;
pub use content::{
    now_ms, validate_kind, validate_slug, validate_status, CmsError, CmsResult, Content,
    ContentFilter, ContentStore, MemoryContentStore,
};
pub use routes::{member_routes, protected_routes, public_routes, CmsHttpState};

use forge_admin_runtime::{
    button_seed, i18n_map, AdminActionSpec, AdminFieldSpec, AdminResourceContribution,
    AdminResourceSpec, MenuContribution, MenuSeed, MigrationContribution, MigrationFragment,
    PermissionContribution, SharedAudit,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.cms";
pub const COMPONENT_KEY: &str = "content.cms";
pub const RESOURCE_ID: &str = "cms.content";
pub const CMS_PERMISSION_CODES: &[&str] = &["cms.access", "cms.manage"];

const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        SCHEMA_BASELINE,
    )]
}

pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID).module_kind(forge_kernel::module::ModuleKind::App)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("content")
        .requires("admin.system")
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    CmsModule::menu_seeds()
}

pub fn contributed_permission_codes() -> Vec<String> {
    CMS_PERMISSION_CODES
        .iter()
        .map(|code| (*code).to_string())
        .collect()
}

pub struct CmsModule {
    store: Arc<dyn ContentStore>,
    audit: SharedAudit,
    tenant_scoped: bool,
    member_enabled: bool,
}

impl CmsModule {
    pub fn new(
        store: Arc<dyn ContentStore>,
        audit: SharedAudit,
        tenant_scoped: bool,
        member_enabled: bool,
    ) -> Self {
        Self {
            store,
            audit,
            tenant_scoped,
            member_enabled,
        }
    }

    fn menu_seeds() -> Vec<MenuSeed> {
        let mut menus = vec![
            MenuSeed {
                id: "forge.app.cms".into(),
                parent_id: None,
                title: "内容".into(),
                title_i18n: i18n_map("内容", "Content"),
                path: None,
                component_key: None,
                permission: None,
                menu_type: "dir".into(),
                redirect: Some("/content/cms".into()),
                sort: 20,
                owner_id: MODULE_ID.into(),
                icon: Some("ri:file-text-line".into()),
                ..MenuSeed::default()
            },
            MenuSeed {
                id: "content.cms".into(),
                parent_id: Some("forge.app.cms".into()),
                title: "内容管理".into(),
                title_i18n: i18n_map("内容管理", "Content admin"),
                path: Some("/content/cms".into()),
                component_key: Some(COMPONENT_KEY.into()),
                permission: Some("cms.access".into()),
                menu_type: "menu".into(),
                sort: 47,
                owner_id: MODULE_ID.into(),
                icon: Some("ri:file-text-line".into()),
                ..MenuSeed::default()
            },
        ];
        menus.push(button_seed(
            "content.cms",
            "cms.manage",
            "管理内容",
            "Manage content",
            1,
            MODULE_ID,
        ));
        menus
    }

    pub fn resource_definition() -> AdminResourceSpec {
        let mut spec = AdminResourceSpec::new(RESOURCE_ID, "cms.access")
            .owner(MODULE_ID)
            .entries(["admin"])
            .require_audit()
            .action(AdminActionSpec::record("create").permission("cms.manage"))
            .action(AdminActionSpec::record("update").permission("cms.manage"))
            .action(AdminActionSpec::record("delete").permission("cms.manage"))
            .field(AdminFieldSpec::text("id").required().read_only())
            .field(AdminFieldSpec::text("kind").required())
            .field(AdminFieldSpec::text("slug").required())
            .field(AdminFieldSpec::text("title").required())
            .field(AdminFieldSpec::text("body"))
            .field(AdminFieldSpec::text("image_url"))
            .field(AdminFieldSpec::text("link_url"))
            .field(AdminFieldSpec::int("sort"))
            .field(AdminFieldSpec::text("status").read_only())
            .field(AdminFieldSpec::text("tenant_id").read_only())
            .field(AdminFieldSpec::int("version").read_only())
            .field(AdminFieldSpec::int("created_at_unix_ms").read_only())
            .field(AdminFieldSpec::int("updated_at_unix_ms").read_only());
        spec.views = ResourceViews {
            list: ViewSpec {
                kind: ViewKind::List,
                enabled: true,
                component_key: Some(COMPONENT_KEY.into()),
                fields: vec![
                    "kind".into(),
                    "slug".into(),
                    "title".into(),
                    "status".into(),
                    "sort".into(),
                    "updated_at_unix_ms".into(),
                ],
                labels: None,
            },
            create: ViewSpec {
                kind: ViewKind::Create,
                enabled: true,
                component_key: None,
                fields: vec![
                    "kind".into(),
                    "slug".into(),
                    "title".into(),
                    "body".into(),
                    "status".into(),
                ],
                labels: None,
            },
            edit: ViewSpec {
                kind: ViewKind::Edit,
                enabled: true,
                component_key: None,
                fields: vec!["title".into(), "body".into(), "status".into()],
                labels: None,
            },
            detail: ViewSpec {
                kind: ViewKind::Detail,
                enabled: true,
                component_key: None,
                fields: vec![
                    "id".into(),
                    "kind".into(),
                    "slug".into(),
                    "title".into(),
                    "body".into(),
                    "image_url".into(),
                    "link_url".into(),
                    "status".into(),
                    "tenant_id".into(),
                    "version".into(),
                ],
                labels: None,
            },
        };
        spec
    }

    fn http_state(&self) -> CmsHttpState {
        CmsHttpState {
            store: Arc::clone(&self.store),
            audit: self.audit.clone(),
            tenant_scoped: self.tenant_scoped,
        }
    }
}

impl Module for CmsModule {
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

impl ContributedModule for CmsModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let state = self.http_state();
        let mut contributions = ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(Self::menu_seeds()),
            permissions: PermissionContribution::from_codes(CMS_PERMISSION_CODES.iter().copied()),
            resources: AdminResourceContribution::from_resources(vec![Self::resource_definition()]),
            public_routes: public_routes(state.clone()),
            protected_routes: protected_routes(state.clone()),
            ..ModuleContributions::default()
        };
        if self.member_enabled {
            contributions.member_routes = member_routes(state);
        }
        Ok(contributions)
    }
}
