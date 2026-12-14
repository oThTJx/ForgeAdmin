//! Affiliate product module (Plan 2 Task 6 / Task 29C).
//!
//! Depends on `forge-module-distribution-api` only — never imports the provider crate.
//! Contributes a pure CPS `DistributionHook` plus an Admin settlement surface.

mod pg;

pub use pg::{AFFILIATE_SETTLEMENT_COLUMNS, AFFILIATE_SETTLEMENT_SCHEMA_SQL};

use forge_admin_runtime::{
    button_seed, i18n_map, mount_resource_crud, AdminActionSpec, AdminFieldSpec,
    AdminResourceContribution, AdminResourceSpec, ColumnType, MenuContribution, MenuSeed,
    MigrationContribution, MigrationFragment, PermissionContribution, PermissionPolicy,
    ResourceDataProvider, ResourceProviderContribution, SharedAdmin, TableResourceProvider,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_data::Executor;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_module_distribution_api::{DistributionHook, MODULE_ID as DISTRIBUTION_MODULE_ID};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.affiliate";

/// Host / CI fixture: menu seeds for this module.
pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    AffiliateModule::menu_seeds()
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    AFFILIATE_PERMISSION_CODES
        .iter()
        .map(|code| (*code).to_string())
        .collect()
}

/// Published permission catalogue for this Module.
pub const AFFILIATE_PERMISSION_CODES: &[&str] = &[
    "affiliate.settlement.access",
    "affiliate.settlement.create",
    "affiliate.settlement.delete",
];
pub const RESOURCE_ID: &str = "affiliate.settlement";
pub const COMPONENT_KEY: &str = "biz.affiliate";
pub const ADMIN_ROUTE_PREFIX: &str = "/admin/affiliate";
pub const TABLE_NAME: &str = "affiliate_settlement";

/// Pure CPS commission policy (`code = "cps"`).
#[derive(Debug, Clone, Copy)]
pub struct CpsRule {
    pub bps: u32,
}

impl DistributionHook for CpsRule {
    fn code(&self) -> &'static str {
        "cps"
    }

    fn priority(&self) -> i32 {
        10
    }

    fn commission_bps(&self, _total_cents: i64, _base_bps: u32) -> u32 {
        self.bps
    }
}

pub struct AffiliateModule {
    rule: CpsRule,
    db: Option<Arc<dyn Executor>>,
}

impl AffiliateModule {
    pub fn new() -> Self {
        Self {
            rule: CpsRule { bps: 1200 },
            db: None,
        }
    }

    pub fn with_bps(bps: u32) -> Self {
        Self {
            rule: CpsRule { bps },
            db: None,
        }
    }

    pub fn with_db(mut self, db: Arc<dyn Executor>) -> Self {
        self.db = Some(db);
        self
    }

    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version("0.2.0")
            .expect("0.2.0 semver")
            .depends_on(DISTRIBUTION_MODULE_ID)
            .depends_on_contract(DISTRIBUTION_MODULE_ID, "^0.2")
            .requires("distribution")
    }

    pub fn resource_definition() -> AdminResourceSpec {
        let mut spec = AdminResourceSpec::new(RESOURCE_ID, "affiliate.settlement.access")
            .owner(MODULE_ID)
            .route_prefix(ADMIN_ROUTE_PREFIX)
            .entries(["admin"])
            .action(AdminActionSpec::record("create").permission("affiliate.settlement.create"))
            .action(AdminActionSpec::record("delete").permission("affiliate.settlement.delete"))
            .field(AdminFieldSpec::text("id").required().read_only())
            .field(AdminFieldSpec::text("order_id").required())
            .field(AdminFieldSpec::int("total_cents").required())
            .field(AdminFieldSpec::int("commission_bps").required())
            .field(AdminFieldSpec::text("rule_code").required())
            // Nullable when tenant mode is off; stamped from principal when required.
            .field(AdminFieldSpec::text("tenant_id").read_only())
            .field(AdminFieldSpec::text("created_at").read_only());
        spec.views = ResourceViews {
            list: ViewSpec {
                kind: ViewKind::List,
                enabled: true,
                component_key: Some(COMPONENT_KEY.into()),
                fields: vec![
                    "id".into(),
                    "order_id".into(),
                    "total_cents".into(),
                    "commission_bps".into(),
                    "rule_code".into(),
                    "tenant_id".into(),
                    "created_at".into(),
                ],
                labels: None,
            },
            create: ViewSpec {
                kind: ViewKind::Create,
                enabled: true,
                component_key: None,
                fields: vec![
                    "order_id".into(),
                    "total_cents".into(),
                    "commission_bps".into(),
                    "rule_code".into(),
                ],
                labels: None,
            },
            edit: ViewSpec {
                kind: ViewKind::Edit,
                enabled: false,
                component_key: None,
                fields: vec![],
                labels: None,
            },
            detail: ViewSpec {
                kind: ViewKind::Detail,
                enabled: true,
                component_key: None,
                fields: AFFILIATE_SETTLEMENT_COLUMNS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                labels: None,
            },
        };
        spec
    }

    fn menu_seeds() -> Vec<MenuSeed> {
        let owner = MODULE_ID;
        let mut menus = vec![MenuSeed {
            id: "biz.affiliate".into(),
            parent_id: None,
            title: "分销联盟".into(),
            title_i18n: i18n_map("分销联盟", "Affiliate"),
            path: Some("/biz/affiliate".into()),
            component_key: Some(COMPONENT_KEY.into()),
            permission: Some("affiliate.settlement.access".into()),
            menu_type: "menu".into(),
            sort: 47,
            owner_id: owner.into(),
            icon: Some("ri:shake-hands-line".into()),
            ..MenuSeed::default()
        }];
        menus.push(button_seed(
            "biz.affiliate",
            "affiliate.settlement.create",
            "新建结算单",
            "Create settlement",
            1,
            owner,
        ));
        menus.push(button_seed(
            "biz.affiliate",
            "affiliate.settlement.delete",
            "删除结算单",
            "Delete settlement",
            2,
            owner,
        ));
        menus
    }

    /// CRUD router for host mounting after [`AdminRuntime`] is built (`.with_state(admin)`).
    pub fn routes() -> axum::Router<SharedAdmin<PermissionPolicy>> {
        mount_resource_crud::<PermissionPolicy>(ADMIN_ROUTE_PREFIX, RESOURCE_ID)
    }

    pub fn build_provider(db: Arc<dyn Executor>) -> Arc<dyn ResourceDataProvider> {
        Arc::new(
            TableResourceProvider::new(
                db,
                TABLE_NAME,
                "id",
                AFFILIATE_SETTLEMENT_COLUMNS.iter().copied(),
            )
            .with_column_types([
                ("total_cents", ColumnType::Int),
                ("commission_bps", ColumnType::Int),
            ]),
        )
    }

    /// Compile/strip markers for `check-strip-matrix` (resource / table / route / UI key).
    pub fn strip_markers() -> AffiliateStripMarkers {
        AffiliateStripMarkers {
            resource_id: RESOURCE_ID,
            table: TABLE_NAME,
            route_prefix: ADMIN_ROUTE_PREFIX,
            component_key: COMPONENT_KEY,
            migration_sql: AFFILIATE_SETTLEMENT_SCHEMA_SQL,
        }
    }
}

/// Markers asserted by host strip-matrix tests when `module-affiliate` is on.
#[derive(Debug, Clone, Copy)]
pub struct AffiliateStripMarkers {
    pub resource_id: &'static str,
    pub table: &'static str,
    pub route_prefix: &'static str,
    pub component_key: &'static str,
    pub migration_sql: &'static str,
}

impl Default for AffiliateModule {
    fn default() -> Self {
        Self::new()
    }
}

pub fn build(exec: forge_data::SharedExecutor) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(
        AffiliateModule::new().with_db(Arc::clone(&exec.0)),
    ))
}

impl Module for AffiliateModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for AffiliateModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let providers = self
            .db
            .clone()
            .map(|db| ResourceProviderContribution::single(RESOURCE_ID, Self::build_provider(db)))
            .unwrap_or_default();
        // CRUD HTTP is mounted by the host after AdminRuntime exists (SharedAdmin state).
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(
                MODULE_ID,
                vec![MigrationFragment::new(
                    1,
                    "schema-baseline",
                    AFFILIATE_SETTLEMENT_SCHEMA_SQL,
                )],
            ),
            menus: MenuContribution::from_seeds(Self::menu_seeds()),
            permissions: PermissionContribution::from_codes([
                "affiliate.settlement.access",
                "affiliate.settlement.create",
                "affiliate.settlement.delete",
            ]),
            resources: AdminResourceContribution::from_resources(vec![Self::resource_definition()]),
            providers,
            distribution_hooks: vec![Arc::new(self.rule)],
            ..ModuleContributions::default()
        })
    }
}

/// Test helper: registers the same `"cps"` code twice (must fail hook install).
pub struct DuplicateCpsModule;

impl Module for DuplicateCpsModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.affiliate.dup")
            .try_version("0.2.0")
            .expect("semver")
            .depends_on(DISTRIBUTION_MODULE_ID)
            .requires("distribution")
    }

    fn initialize<'a>(
        &'a self,
        _: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for DuplicateCpsModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions {
            distribution_hooks: vec![
                Arc::new(CpsRule { bps: 1200 }),
                Arc::new(CpsRule { bps: 1300 }),
            ],
            ..ModuleContributions::default()
        })
    }
}
