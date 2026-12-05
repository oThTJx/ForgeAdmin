//! Mall consumer module (Plan 2 Task 5).
//!
//! Depends on `forge-module-distribution-api` only — never reads distribution tables.

mod service;

pub use service::{MallOrder, MallOrderService, MemoryRetryQueue};

use forge_admin_runtime::{
    i18n_map, AdminFieldSpec, AdminResourceContribution, AdminResourceSpec, MenuContribution,
    MenuSeed, MigrationContribution, MigrationFragment, PermissionContribution,
};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor, CapabilityInvoker,
    CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass, ModuleContextBridge,
};
use forge_kernel::core::{ActorKind, Identity, ModuleContext, ModuleId};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_module_distribution_api::{
    DistributionService, SharedDistributionService, MODULE_ID as DISTRIBUTION_MODULE_ID,
};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.mall";
const RESOURCE_ID: &str = "mall.order";

const MALL_ORDER_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS mall_order (
    id TEXT PRIMARY KEY,
    buyer_id TEXT NOT NULL,
    total_cents BIGINT NOT NULL,
    accrual_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
"#;

pub struct MallModule {
    orders: Arc<MallOrderService>,
}

impl MallModule {
    /// Inject the distribution contract (same Arc the provider binds in DI).
    pub fn new(distribution: Arc<dyn DistributionService>) -> Self {
        Self {
            orders: Arc::new(MallOrderService::new(distribution)),
        }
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

    fn resource_definition() -> AdminResourceSpec {
        let mut spec = AdminResourceSpec::new(RESOURCE_ID, "mall.order.access")
            .owner(MODULE_ID)
            .entries(["admin"])
            .field(AdminFieldSpec::text("id").required().read_only())
            .field(AdminFieldSpec::text("buyer_id").required())
            .field(AdminFieldSpec::int("total_cents"))
            .field(AdminFieldSpec::text("accrual_id").read_only());
        spec.views = ResourceViews {
            list: ViewSpec {
                kind: ViewKind::List,
                enabled: true,
                component_key: None,
                fields: vec![
                    "id".into(),
                    "buyer_id".into(),
                    "total_cents".into(),
                    "accrual_id".into(),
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
                fields: vec![
                    "id".into(),
                    "buyer_id".into(),
                    "total_cents".into(),
                    "accrual_id".into(),
                ],
                labels: None,
            },
        };
        spec
    }

    fn menu_seeds() -> Vec<MenuSeed> {
        vec![MenuSeed {
            id: "biz.mall".into(),
            parent_id: None,
            title: "商城".into(),
            title_i18n: i18n_map("商城", "Mall"),
            path: Some("/biz/mall".into()),
            component_key: Some("biz.mall".into()),
            permission: Some("mall.order.access".into()),
            menu_type: "menu".into(),
            sort: 46,
            owner_id: MODULE_ID.into(),
        }]
    }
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
            let buyer = input
                .get("buyer_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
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
                .create_order(&mctx, buyer, total, order_id.as_deref())
            {
                Ok(order) => Ok(json!({
                    "order_id": order.id,
                    "accrual_id": order.accrual_id,
                    "total_cents": order.total_cents,
                })),
                Err(e) => Err(forge_contracts::capability::CapabilityError::new(
                    forge_contracts::capability::CapabilityErrorCode::Unknown,
                    e,
                )),
            }
        })
    }
}

forge_kernel::forge_module_registration!(
    MODULE_ID,
    MallModule::catalog_descriptor,
    |ctx| {
        let shared = ctx.require::<SharedDistributionService>()?;
        Ok(Arc::new(MallModule::new(Arc::clone(&shared.0))) as Arc<dyn Module>)
    }
);

impl Module for MallModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        let orders = Arc::clone(&self.orders);
        registrar
            .services()
            .bind::<MallOrderService>(move || Ok(Arc::clone(&orders)))
            .map_err(|e| forge_kernel::module::ModuleError::Message(e.to_string()))?;

        let contrib = CapabilityContribution::try_new(
            ModuleId::new(MODULE_ID),
            Self::bindings(Arc::clone(&self.orders)),
        )
        .map_err(|e| forge_kernel::module::ModuleError::Message(e.to_string()))?;
        registrar.contribute_merge(contrib, |dst, src| dst.merge(src))?;

        registrar.contribute_merge(
            MigrationContribution::from_fragments(
                MODULE_ID,
                vec![MigrationFragment::new(
                    210,
                    "forge.module.mall:order-init",
                    MALL_ORDER_SCHEMA_SQL,
                )],
            ),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            MenuContribution::from_seeds(Self::menu_seeds()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            PermissionContribution::from_codes(["mall.order.access", "mall.order.create"]),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            AdminResourceContribution::from_resources(vec![Self::resource_definition()]),
            |dst, src| dst.merge(src),
        )?;
        Ok(())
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
