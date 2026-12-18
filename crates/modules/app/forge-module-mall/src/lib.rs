//! Commerce module: merchants, catalog, inventory, orders, refunds, settlements.
//!
//! Single-merchant deployments sell only `default_merchant`; multi-merchant
//! deployments manage merchants and settle each one independently.

pub mod commerce;
mod outbox;
#[cfg(feature = "payment")]
pub mod payment_bridge;
mod routes;

#[cfg(feature = "postgres")]
pub use commerce::PgCommerceStore;
pub use commerce::{
    Category, CheckoutLine, CheckoutRequest, CommerceError, CommerceResult, CommerceStore,
    MallMode, MallNotifier, MallService, MemoryCommerceStore, Merchant, MerchantLedgerEntry, Money,
    Order, OrderEvent, OrderFilter, OrderItem, OrderView, PaidOrder, PaymentRecord, Product,
    ProductFilter, ProductView, Refund, RefundDecision, RefundGateway, RefundRequest, Settlement,
    ShipOrder, Shipment, Sku,
};
pub use routes::{member_routes, protected_routes, MallHttpState};

use forge_admin_runtime::{
    button_seed, i18n_map, AdminActionSpec, AdminFieldSpec, AdminResourceContribution,
    AdminResourceSpec, MenuContribution, MenuSeed, MenuSurface, MigrationContribution,
    MigrationFragment, PermissionContribution, SharedAudit,
};
use forge_analytics::{DescriptorOnlyHandler, MetricContribution};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_contracts::analytics::{LocalizedText, MetricAgg, MetricDescriptor, MetricUnit};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.mall";
pub const COMPONENT_KEY: &str = "biz.mall";
pub const RESOURCE_ID: &str = "mall.order";
pub const TABLE_NAME: &str = "mall_order";
pub const METRIC_ORDERS_COUNT: &str = "mall.orders.count";
pub const METRIC_GMV: &str = "mall.gmv";

const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

pub const MALL_PERMISSION_CODES: &[&str] = &[
    "mall.access",
    "mall.merchant.manage",
    "mall.product.manage",
    "mall.promotion.manage",
    "mall.inventory.adjust",
    "mall.order.manage",
    "mall.refund.manage",
    "mall.member.manage",
    "mall.review.manage",
    "mall.invoice.manage",
    "mall.settlement.manage",
];

pub struct MallModule {
    service: Arc<MallService>,
    audit: SharedAudit,
    tenant_scoped: bool,
    member_enabled: bool,
    refund_gateway: Option<Arc<dyn RefundGateway>>,
    notifier: Option<Arc<dyn MallNotifier>>,
}

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        SCHEMA_BASELINE,
    )]
}

pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .module_kind(forge_kernel::module::ModuleKind::App)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("commerce.order_settled")
        .provides("commerce.order_refunded")
        .requires("admin.system")
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    MallModule::menu_seeds()
}

/// Mall application picker metadata (not a navigation menu).
pub fn application_surface() -> forge_admin_runtime::ApplicationSurface {
    forge_admin_runtime::ApplicationSurface {
        title: "商城".into(),
        title_i18n: i18n_map("商城", "Commerce"),
        icon: Some("ri:store-2-line".into()),
        sort: 10,
        home_path: "/biz/mall".into(),
        includes: forge_admin_runtime::ShellIncludes {
            required: &["identity.staff", "dict.shared"],
            optional: &["content.editorial"],
        },
    }
}

pub fn contributed_permission_codes() -> Vec<String> {
    MALL_PERMISSION_CODES
        .iter()
        .map(|code| (*code).to_string())
        .collect()
}

impl MallModule {
    pub fn new(
        store: Arc<dyn CommerceStore>,
        mode: MallMode,
        default_merchant: String,
        audit: SharedAudit,
        tenant_scoped: bool,
        member_enabled: bool,
        refund_gateway: Option<Arc<dyn RefundGateway>>,
        notifier: Option<Arc<dyn MallNotifier>>,
    ) -> Self {
        Self {
            service: Arc::new(MallService::new(store, mode, default_merchant)),
            audit,
            tenant_scoped,
            member_enabled,
            refund_gateway,
            notifier,
        }
    }

    fn menu_seeds() -> Vec<MenuSeed> {
        let owner = MODULE_ID;
        let mut menus = vec![MenuSeed {
            id: "biz.mall".into(),
            parent_id: None,
            title: "商城管理".into(),
            title_i18n: i18n_map("商城管理", "Commerce admin"),
            path: Some("/biz/mall".into()),
            component_key: Some(COMPONENT_KEY.into()),
            permission: Some("mall.access".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 46,
            owner_id: owner.into(),
            icon: Some("ri:store-2-line".into()),
            ..MenuSeed::default()
        }];
        menus.push(button_seed(
            "biz.mall",
            "mall.merchant.manage",
            "管理商户",
            "Manage merchants",
            1,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.product.manage",
            "管理商品",
            "Manage products",
            2,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.promotion.manage",
            "管理优惠",
            "Manage promotions",
            3,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.inventory.adjust",
            "调整库存",
            "Adjust inventory",
            4,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.order.manage",
            "处理订单",
            "Manage orders",
            5,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.refund.manage",
            "处理退款",
            "Manage refunds",
            6,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.member.manage",
            "会员等级",
            "Member levels",
            7,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.review.manage",
            "审核评价",
            "Moderate reviews",
            8,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.invoice.manage",
            "处理发票",
            "Handle invoices",
            9,
            owner,
            MenuSurface::Capability,
        ));
        menus.push(button_seed(
            "biz.mall",
            "mall.settlement.manage",
            "商户结算",
            "Settle merchants",
            10,
            owner,
            MenuSurface::Capability,
        ));
        menus
    }

    pub fn resource_definition() -> AdminResourceSpec {
        let mut spec = AdminResourceSpec::new(RESOURCE_ID, "mall.access")
            .owner(MODULE_ID)
            .entries(["admin"])
            .require_audit()
            .action(AdminActionSpec::record("pay").permission("mall.order.manage"))
            .action(AdminActionSpec::record("ship").permission("mall.order.manage"))
            .action(AdminActionSpec::record("deliver").permission("mall.order.manage"))
            .action(AdminActionSpec::record("cancel").permission("mall.order.manage"))
            .action(AdminActionSpec::record("refund").permission("mall.refund.manage"))
            .field(AdminFieldSpec::text("id").required().read_only())
            .field(AdminFieldSpec::text("order_no").required().read_only())
            .field(AdminFieldSpec::text("checkout_no").required().read_only())
            .field(AdminFieldSpec::text("merchant_id").required().read_only())
            .field(AdminFieldSpec::text("buyer_id").required().read_only())
            .field(AdminFieldSpec::text("status").read_only())
            .field(AdminFieldSpec::text("payment_status").read_only())
            .field(AdminFieldSpec::text("fulfillment_status").read_only())
            .field(AdminFieldSpec::int("total_cents").read_only())
            .field(AdminFieldSpec::int("payable_cents").read_only())
            .field(AdminFieldSpec::int("paid_cents").read_only())
            .field(AdminFieldSpec::int("refunded_cents").read_only())
            .field(AdminFieldSpec::text("tenant_id").read_only())
            .field(AdminFieldSpec::int("version").read_only())
            .field(AdminFieldSpec::int("created_at_unix_ms").read_only());
        spec.views = ResourceViews {
            list: ViewSpec {
                kind: ViewKind::List,
                enabled: true,
                component_key: Some(COMPONENT_KEY.into()),
                fields: vec![
                    "order_no".into(),
                    "merchant_id".into(),
                    "buyer_id".into(),
                    "status".into(),
                    "payment_status".into(),
                    "fulfillment_status".into(),
                    "payable_cents".into(),
                    "created_at_unix_ms".into(),
                ],
                labels: None,
            },
            create: ViewSpec {
                kind: ViewKind::Create,
                enabled: false,
                component_key: None,
                fields: Vec::new(),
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
                    "order_no".into(),
                    "checkout_no".into(),
                    "merchant_id".into(),
                    "buyer_id".into(),
                    "status".into(),
                    "payment_status".into(),
                    "fulfillment_status".into(),
                    "total_cents".into(),
                    "payable_cents".into(),
                    "paid_cents".into(),
                    "refunded_cents".into(),
                    "tenant_id".into(),
                    "version".into(),
                    "created_at_unix_ms".into(),
                ],
                labels: None,
            },
        };
        spec
    }

    pub fn metric_descriptors() -> Vec<MetricDescriptor> {
        let policy = forge_contracts::capability::CapabilityPolicy {
            policy: "mall.analytics".into(),
            permissions: vec!["mall.access".into()],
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
                time_field: "created_at_unix_ms".into(),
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
                aggregation: MetricAgg::sum("payable_cents"),
                time_field: "created_at_unix_ms".into(),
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

    fn http_state(&self) -> MallHttpState {
        MallHttpState {
            service: Arc::clone(&self.service),
            audit: self.audit.clone(),
            tenant_scoped: self.tenant_scoped,
            refund_gateway: self.refund_gateway.clone(),
            notifier: self.notifier.clone(),
            ensured_defaults: Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new())),
        }
    }
}

impl Module for MallModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        // Defaults are product-scoped rows and are ensured lazily in the first
        // product-context request, never from a tenant-less boot context.
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for MallModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let state = self.http_state();
        let mut contributions = ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(Self::menu_seeds()),
            permissions: PermissionContribution::from_codes(MALL_PERMISSION_CODES.iter().copied()),
            resources: AdminResourceContribution::from_resources(vec![Self::resource_definition()]),
            metrics: Self::metric_contribution(),
            protected_routes: protected_routes(state.clone()),
            application_surfaces: forge_admin_runtime::ApplicationSurfaceContribution {
                surfaces: vec![(MODULE_ID.into(), application_surface())],
            },
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec!["/admin/mall".into(), "/admin/mall.order".into()],
                }],
            },
            ..ModuleContributions::default()
        };
        if self.member_enabled {
            contributions.member_routes = member_routes(state);
        }
        Ok(contributions)
    }
}

#[cfg(test)]
mod surface_tests {
    #[test]
    fn surface_includes_match_spec() {
        let s = super::application_surface();
        assert_eq!(s.includes.required, &["identity.staff", "dict.shared"]);
        assert_eq!(s.includes.optional, &["content.editorial"]);
    }
}
