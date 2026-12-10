//! Mall consumer module (Plan 2 Task 5 / Task 29B product surface).
//!
//! Depends on `forge-module-distribution-api` only — never reads distribution tables.

mod actions;
mod pg;
mod service;

pub use actions::{register_actions, CancelOrderAction};
pub use pg::{MALL_ORDER_COLUMNS, MALL_ORDER_SCHEMA_SQL};
pub use service::{MallOrder, MallOrderService, MemoryRetryQueue};

use forge_admin_runtime::{
    button_seed, i18n_map, mount_resource_crud, AdminActionSpec, AdminFieldSpec,
    AdminResourceContribution, AdminResourceSpec, ColumnType, MenuContribution, MenuSeed,
    MigrationContribution, MigrationFragment, PermissionContribution, PermissionPolicy,
    ResourceDataProvider, ResourceProviderContribution, SharedAdmin, TableResourceProvider,
};
use forge_analytics::{DescriptorOnlyHandler, MetricContribution};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_contracts::analytics::{LocalizedText, MetricAgg, MetricDescriptor, MetricUnit};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor, CapabilityInvoker,
    CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass, ModuleContextBridge,
};
use forge_data::Executor;
use forge_kernel::core::{ActorKind, Identity, ModuleContext, ModuleId};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_module_distribution_api::{
    DistributionService, SharedDistributionService, MODULE_ID as DISTRIBUTION_MODULE_ID,
};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.mall";

/// Host / CI fixture: menu seeds for this module.
pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    MallModule::menu_seeds()
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    MALL_PERMISSION_CODES
        .iter()
        .map(|code| (*code).to_string())
        .collect()
}

/// Published permission catalogue for this Module.
pub const MALL_PERMISSION_CODES: &[&str] = &[
    "mall.order.access",
    "mall.order.create",
    "mall.order.delete",
    "mall.order.cancel",
];
pub const RESOURCE_ID: &str = "mall.order";
pub const COMPONENT_KEY: &str = "biz.mall";
pub const ADMIN_ROUTE_PREFIX: &str = "/admin/mall";
pub const TABLE_NAME: &str = "mall_order";
pub const METRIC_ORDERS_COUNT: &str = "mall.orders.count";
pub const METRIC_GMV: &str = "mall.gmv";

pub struct MallModule {
    db: Option<Arc<dyn Executor>>,
    orders: Arc<MallOrderService>,
}

impl MallModule {
    /// Distribution contract only (unit tests / capability path).
    pub fn new(distribution: Arc<dyn DistributionService>) -> Self {
        Self {
            db: None,
            orders: Arc::new(MallOrderService::new(distribution)),
        }
    }

    /// Attach host Executor for Admin CRUD provider + `/admin/mall` routes.
    pub fn with_db(mut self, db: Arc<dyn Executor>) -> Self {
        self.db = Some(db.clone());
        self.orders.set_db(db);
        self
    }

    pub fn orders(&self) -> Arc<MallOrderService> {
        Arc::clone(&self.orders)
    }

    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version("0.2.0")
            .expect("0.2.0 semver")
            .depends_on(DISTRIBUTION_MODULE_ID)
            .depends_on_contract(DISTRIBUTION_MODULE_ID, "^0.2")
            .requires("distribution")
    }

    fn order_descriptor() -> CapabilityDescriptor {
        CapabilityDescriptor::builder("mall.order.create")
            .version("0.2.0")
            .description("Create a mall order")
            .kind(CapabilityKind::Command)
            .policy(CapabilityPolicy {
                policy: "mall.write".into(),
                permissions: vec!["mall.order.create".into()],
                scopes: vec![],
                obligations: vec![],
            })
            .effect(EffectClass::Mutating)
            .idempotency(IdempotencyClass::Required)
            .audit(AuditClass::Required)
            .trace(true)
            .build()
            .expect("mall.order.create descriptor")
    }

    fn bindings(orders: Arc<MallOrderService>) -> Vec<CapabilityBinding> {
        vec![CapabilityBinding::new(
            Self::order_descriptor(),
            Arc::new(CreateOrderInvoker { orders }),
        )]
    }

    pub fn resource_definition() -> AdminResourceSpec {
        let mut spec = AdminResourceSpec::new(RESOURCE_ID, "mall.order.access")
            .owner(MODULE_ID)
            .route_prefix(ADMIN_ROUTE_PREFIX)
            .entries(["admin"])
            .soft_delete("deleted")
            .optimistic_lock("version")
            .action(AdminActionSpec::record("create").permission("mall.order.create"))
            .action(AdminActionSpec::record("delete").permission("mall.order.delete"))
            .action(
                AdminActionSpec::record("cancel")
                    .permission("mall.order.cancel")
                    .require_audit(),
            )
            .field(AdminFieldSpec::text("id").required().read_only())
            .field(AdminFieldSpec::text("buyer_id").required())
            .field(AdminFieldSpec::int("total_cents").required())
            .field(AdminFieldSpec::text("accrual_id").read_only())
            .field(AdminFieldSpec::text("status").read_only())
            .field(AdminFieldSpec::bool("deleted").read_only())
            .field(AdminFieldSpec::text("created_at").read_only());
        // `optimistic_lock("version")` already injects the version Int field.
        spec.views = ResourceViews {
            list: ViewSpec {
                kind: ViewKind::List,
                enabled: true,
                component_key: Some(COMPONENT_KEY.into()),
                fields: vec![
                    "id".into(),
                    "buyer_id".into(),
                    "total_cents".into(),
                    "accrual_id".into(),
                    "status".into(),
                    "created_at".into(),
                ],
                labels: None,
            },
            create: ViewSpec {
                kind: ViewKind::Create,
                enabled: true,
                component_key: None,
                fields: vec!["buyer_id".into(), "total_cents".into()],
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
                fields: MALL_ORDER_COLUMNS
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
            id: "biz.mall".into(),
            parent_id: None,
            title: "商城".into(),
            title_i18n: i18n_map("商城", "Mall"),
            path: Some("/biz/mall".into()),
            component_key: Some(COMPONENT_KEY.into()),
            permission: Some("mall.order.access".into()),
            menu_type: "menu".into(),
            sort: 46,
            owner_id: owner.into(),
            icon: Some("ri:store-2-line".into()),
            ..MenuSeed::default()
        }];
        menus.push(button_seed(
            "biz.mall",
            "mall.order.create",
            "新建订单",
            "Create order",
            1,
            owner,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.order.delete",
            "删除订单",
            "Delete order",
            2,
            owner,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.order.cancel",
            "取消订单",
            "Cancel order",
            3,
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
            TableResourceProvider::new(db, TABLE_NAME, "id", MALL_ORDER_COLUMNS.iter().copied())
                .with_column_types([
                    ("total_cents", ColumnType::Int),
                    ("deleted", ColumnType::Bool),
                    ("version", ColumnType::Int),
                ]),
        )
    }

    /// Strip-matrix helpers (table / route / resource / component).
    pub fn strip_markers() -> MallStripMarkers {
        MallStripMarkers {
            resource_id: RESOURCE_ID,
            table: TABLE_NAME,
            route_prefix: ADMIN_ROUTE_PREFIX,
            component_key: COMPONENT_KEY,
            migration_sql: MALL_ORDER_SCHEMA_SQL,
        }
    }

    pub fn metric_descriptors() -> Vec<MetricDescriptor> {
        let policy = CapabilityPolicy {
            policy: "mall.analytics".into(),
            permissions: vec!["mall.order.access".into()],
            scopes: vec![],
            obligations: vec![],
        };
        vec![
            MetricDescriptor {
                id: METRIC_ORDERS_COUNT.into(),
                title: LocalizedText::new("Mall orders count").with_zh_cn("商城订单数"),
                synonyms: vec!["orders".into(), "count".into()],
                unit: MetricUnit::Count,
                aggregation: MetricAgg::Count,
                time_field: "created_at".into(),
                source: TABLE_NAME.into(),
                dimensions: vec![],
                filters: vec![],
                policy: policy.clone(),
            },
            MetricDescriptor {
                id: METRIC_GMV.into(),
                title: LocalizedText::new("Mall GMV").with_zh_cn("商城GMV"),
                synonyms: vec!["gmv".into(), "revenue".into()],
                unit: MetricUnit::Money,
                aggregation: MetricAgg::sum("total_cents"),
                time_field: "created_at".into(),
                source: TABLE_NAME.into(),
                dimensions: vec![],
                filters: vec![],
                policy,
            },
        ]
    }

    pub fn metric_contribution() -> MetricContribution {
        let metrics = Self::metric_descriptors();
        MetricContribution::new(
            metrics.clone(),
            Arc::new(DescriptorOnlyHandler::new(metrics)),
        )
    }
}

/// Observable strip surface for CI / unit tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MallStripMarkers {
    pub resource_id: &'static str,
    pub table: &'static str,
    pub route_prefix: &'static str,
    pub component_key: &'static str,
    pub migration_sql: &'static str,
}

struct CreateOrderInvoker {
    orders: Arc<MallOrderService>,
}

impl CapabilityInvoker for CreateOrderInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: forge_contracts::capability::CapabilityInvokeContext,
        input: Value,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<Value, forge_contracts::capability::CapabilityError>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let mctx = ModuleContext::from_invoke(ctx, ActorKind::User);
            let buyer = input.get("buyer_id").and_then(|v| v.as_str()).unwrap_or("");
            let total = input
                .get("total_cents")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let order_id = input
                .get("order_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            match self
                .orders
                .create_order_async(&mctx, buyer, total, order_id.as_deref())
                .await
            {
                Ok(order) => Ok(json!({
                    "order_id": order.id,
                    "accrual_id": order.accrual_id,
                    "total_cents": order.total_cents,
                    "status": order.status,
                })),
                Err(e) => Err(forge_contracts::capability::CapabilityError::new(
                    forge_contracts::capability::CapabilityErrorCode::Unknown,
                    e,
                )),
            }
        })
    }
}

pub fn build(
    exec: forge_data::SharedExecutor,
    shared: SharedDistributionService,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(
        MallModule::new(Arc::clone(&shared.0)).with_db(Arc::clone(&exec.0)),
    ))
}

impl Module for MallModule {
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

impl ContributedModule for MallModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let capability = CapabilityContribution::try_new(
            ModuleId::new(MODULE_ID),
            Self::bindings(Arc::clone(&self.orders)),
        )
        .map_err(|e| forge_kernel::module::ModuleError::Message(e.to_string()))?;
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
                    210,
                    "forge.module.mall:order-init",
                    MALL_ORDER_SCHEMA_SQL,
                )],
            ),
            menus: MenuContribution::from_seeds(Self::menu_seeds()),
            permissions: PermissionContribution::from_codes(MALL_PERMISSION_CODES.iter().copied()),
            resources: AdminResourceContribution::from_resources(vec![Self::resource_definition()]),
            providers,
            metrics: Self::metric_contribution(),
            capabilities: vec![capability],
            ..ModuleContributions::default()
        })
    }
}

pub fn test_user_ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("mall-user".into()),
            ..Identity::default()
        },
        tenant: None,
        trace_id: "t-mall".into(),
        actor: ActorKind::User,
    }
}
