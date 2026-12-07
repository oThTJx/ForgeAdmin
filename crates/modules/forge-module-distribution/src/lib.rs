//! Distribution provider module (Plan 2 Task 4 / Task 29A product surface).

mod pg;
mod service;

pub use forge_module_distribution_api as api;
pub use pg::{DISTRIBUTION_ACCRUAL_COLUMNS, DISTRIBUTION_ACCRUAL_SCHEMA_SQL};
pub use service::{DefaultCommissionHook, MemoryDistributionService};

use forge_admin_runtime::{
    i18n_map, mount_resource_crud, AdminActionSpec, AdminFieldSpec, AdminResourceContribution,
    AdminResourceSpec, ColumnType, MenuContribution, MenuSeed, MigrationContribution,
    MigrationFragment, PermissionContribution, PermissionPolicy, ResourceDataProvider,
    ResourceProviderContribution, TableResourceProvider, UiSlotContribution, UiSlotSpec,
};
use forge_analytics::{DescriptorOnlyHandler, MetricContribution};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_contracts::analytics::{LocalizedText, MetricAgg, MetricDescriptor, MetricUnit};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor, CapabilityInvoker,
    CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass, ModuleContextBridge,
};
use forge_data::Executor;
use forge_kernel::core::{ActorKind, Identity, ModuleContext, ModuleId};
use forge_kernel::module::ContributionRegistry;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleError, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_module_distribution_api::{
    assert_unique_hook_codes, AccrualId, DistributionHook, DistributionHooks, DistributionService,
    DistributionSurface, SharedDistributionService, METRIC_COMMISSION, MODULE_ID,
};
use forge_web::{Router, RouterContribution};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub use forge_module_distribution_api::MODULE_ID as DISTRIBUTION_MODULE_ID;

pub const RESOURCE_ID: &str = "distribution.plan";
pub const COMPONENT_KEY: &str = "biz.distribution";
pub const ADMIN_ROUTE_PREFIX: &str = "/admin/distribution";
pub const TABLE_NAME: &str = "distribution_accrual";

/// Capability surface list (conformance: every id must have a binding).
pub struct DistributionModuleSurface;

impl DistributionSurface for DistributionModuleSurface {
    fn capability_ids() -> &'static [&'static str] {
        &["distribution.plan_for", "distribution.accrue"]
    }
}

pub struct DistributionModule {
    service: Arc<MemoryDistributionService>,
    db: Option<Arc<dyn Executor>>,
}

impl DistributionModule {
    /// Demo / unit-test constructor (memory-only; no Admin CRUD provider).
    pub fn memory() -> Self {
        let service = Arc::new(MemoryDistributionService::new());
        service.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
        Self { service, db: None }
    }

    /// Product host: reuse the shared memory service + optional Executor for PG.
    pub fn from_service(service: Arc<MemoryDistributionService>) -> Self {
        Self { service, db: None }
    }

    pub fn with_db(mut self, db: Arc<dyn Executor>) -> Self {
        self.db = Some(db);
        self
    }

    pub fn service(&self) -> Arc<MemoryDistributionService> {
        Arc::clone(&self.service)
    }

    /// Apply merged `HookSet<Arc<dyn DistributionHook>>` from contributions.
    pub fn install_contribution_hooks(
        service: &MemoryDistributionService,
        contributions: &ContributionRegistry,
    ) -> ModuleResult<()> {
        let hooks = contributions
            .get::<DistributionHooks>()
            .cloned()
            .unwrap_or_default();
        assert_unique_hook_codes(&hooks).map_err(|e| ModuleError::Message(e.to_string()))?;
        service.set_hooks(hooks);
        Ok(())
    }

    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version("0.2.0")
            .expect("0.2.0 semver")
            .provides("distribution")
    }

    fn policy_query() -> CapabilityPolicy {
        CapabilityPolicy {
            policy: "distribution.read".into(),
            permissions: vec!["distribution.plan.access".into()],
            scopes: vec![],
            obligations: vec![],
        }
    }

    fn policy_command() -> CapabilityPolicy {
        CapabilityPolicy {
            policy: "distribution.write".into(),
            permissions: vec!["distribution.plan.accrue".into()],
            scopes: vec![],
            obligations: vec![],
        }
    }

    fn plan_descriptor() -> CapabilityDescriptor {
        CapabilityDescriptor::builder("distribution.plan_for")
            .version("0.2.0")
            .kind(CapabilityKind::Query)
            .policy(Self::policy_query())
            .effect(EffectClass::ReadOnly)
            .idempotency(IdempotencyClass::NotApplicable)
            .audit(AuditClass::NotApplicable)
            .trace(true)
            .build()
            .expect("plan descriptor")
    }

    fn accrue_descriptor() -> CapabilityDescriptor {
        CapabilityDescriptor::builder("distribution.accrue")
            .version("0.2.0")
            .kind(CapabilityKind::Command)
            .policy(Self::policy_command())
            .effect(EffectClass::Mutating)
            .idempotency(IdempotencyClass::Required)
            .audit(AuditClass::Required)
            .trace(true)
            .build()
            .expect("accrue descriptor")
    }

    fn bindings(
        service: Arc<MemoryDistributionService>,
        db: Option<Arc<dyn Executor>>,
    ) -> Vec<CapabilityBinding> {
        let plan_svc = Arc::clone(&service);
        vec![
            CapabilityBinding::new(
                Self::plan_descriptor(),
                Arc::new(PlanInvoker { service: plan_svc }),
            ),
            CapabilityBinding::new(
                Self::accrue_descriptor(),
                Arc::new(AccrueInvoker { service, db }),
            ),
        ]
    }

    pub fn resource_definition() -> AdminResourceSpec {
        let mut spec = AdminResourceSpec::new(RESOURCE_ID, "distribution.plan.access")
            .owner(MODULE_ID)
            .route_prefix(ADMIN_ROUTE_PREFIX)
            .entries(["admin"])
            .action(AdminActionSpec::record("create").permission("distribution.plan.create"))
            .action(AdminActionSpec::record("delete").permission("distribution.plan.delete"))
            .field(AdminFieldSpec::text("id").required().read_only())
            .field(AdminFieldSpec::text("idempotency_key").required())
            .field(AdminFieldSpec::text("order_id").required())
            .field(AdminFieldSpec::int("total_cents").required())
            .field(AdminFieldSpec::int("commission_bps"))
            .field(AdminFieldSpec::text("buyer_id"))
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
                    "buyer_id".into(),
                    "created_at".into(),
                ],
                labels: None,
            },
            create: ViewSpec {
                kind: ViewKind::Create,
                enabled: true,
                component_key: None,
                fields: vec![
                    "idempotency_key".into(),
                    "order_id".into(),
                    "total_cents".into(),
                    "commission_bps".into(),
                    "buyer_id".into(),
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
                fields: DISTRIBUTION_ACCRUAL_COLUMNS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                labels: None,
            },
        };
        spec
    }

    fn menu_seeds() -> Vec<MenuSeed> {
        vec![MenuSeed {
            id: "biz.distribution".into(),
            parent_id: None,
            title: "分销".into(),
            title_i18n: i18n_map("分销", "Distribution"),
            path: Some("/biz/distribution".into()),
            component_key: Some(COMPONENT_KEY.into()),
            permission: Some("distribution.plan.access".into()),
            menu_type: "menu".into(),
            sort: 45,
            owner_id: MODULE_ID.into(),
        }]
    }

    fn migration_contribution() -> MigrationContribution {
        MigrationContribution::from_fragments(
            MODULE_ID,
            vec![MigrationFragment::new(
                200,
                "forge.module.distribution:accrual-init",
                DISTRIBUTION_ACCRUAL_SCHEMA_SQL,
            )],
        )
    }

    pub fn routes() -> Router {
        mount_resource_crud::<PermissionPolicy>(ADMIN_ROUTE_PREFIX, RESOURCE_ID)
    }

    pub fn build_provider(db: Arc<dyn Executor>) -> Arc<dyn ResourceDataProvider> {
        Arc::new(
            TableResourceProvider::new(
                db,
                TABLE_NAME,
                "id",
                DISTRIBUTION_ACCRUAL_COLUMNS.iter().copied(),
            )
            .with_column_types([
                ("total_cents", ColumnType::Int),
                ("commission_bps", ColumnType::Int),
            ]),
        )
    }

    /// Strip / schema helper: commission tab slot contributed when this Module is linked.
    pub fn ui_slots() -> Vec<UiSlotSpec> {
        vec![UiSlotSpec::new(
            "mall.order.detail",
            "biz.distribution.commission",
            10,
        )]
    }

    pub fn metric_descriptors() -> Vec<MetricDescriptor> {
        vec![MetricDescriptor {
            id: METRIC_COMMISSION.into(),
            title: LocalizedText::new("Distribution commission").with_zh_cn("分销佣金"),
            synonyms: vec!["commission".into()],
            unit: MetricUnit::Money,
            aggregation: MetricAgg::sum("commission_cents"),
            time_field: "accrued_at".into(),
            source: TABLE_NAME.into(),
            dimensions: vec![],
            filters: vec![],
            policy: CapabilityPolicy {
                policy: "distribution.analytics".into(),
                permissions: vec!["distribution.plan.access".into()],
                scopes: vec![],
                obligations: vec![],
            },
        }]
    }

    pub fn metric_contribution() -> MetricContribution {
        let metrics = Self::metric_descriptors();
        MetricContribution::new(
            metrics.clone(),
            Arc::new(DescriptorOnlyHandler::new(metrics)),
        )
    }
}

struct PlanInvoker {
    service: Arc<MemoryDistributionService>,
}

impl CapabilityInvoker for PlanInvoker {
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
            match self.service.plan_for(&mctx, buyer, total) {
                Ok(plan) => Ok(json!(plan)),
                Err(e) => Err(forge_contracts::capability::CapabilityError::new(
                    forge_contracts::capability::CapabilityErrorCode::Unknown,
                    e.to_string(),
                )),
            }
        })
    }
}

struct AccrueInvoker {
    service: Arc<MemoryDistributionService>,
    db: Option<Arc<dyn Executor>>,
}

impl CapabilityInvoker for AccrueInvoker {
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
            use forge_kernel::core::IdempotencyKey;
            let key_raw = ctx
                .idempotency_key
                .clone()
                .or_else(|| {
                    input
                        .get("idempotency_key")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_default();
            let mctx = ModuleContext::from_invoke(ctx, ActorKind::User);
            let key = IdempotencyKey::new(key_raw).map_err(|e| {
                forge_contracts::capability::CapabilityError::new(
                    forge_contracts::capability::CapabilityErrorCode::SchemaInvalid,
                    e.to_string(),
                )
            })?;
            let order_id = input.get("order_id").and_then(|v| v.as_str()).unwrap_or("");
            let total = input
                .get("total_cents")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let buyer_id = input
                .get("buyer_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            // Prefer durable PG when the host wired an Executor.
            if let Some(db) = &self.db {
                if let Some(existing) =
                    pg::find_accrual_id_by_key(db, key.as_str())
                        .await
                        .map_err(|e| {
                            forge_contracts::capability::CapabilityError::new(
                                forge_contracts::capability::CapabilityErrorCode::Unknown,
                                e,
                            )
                        })?
                {
                    return Ok(json!({ "accrual_id": existing }));
                }
            }

            let id = self
                .service
                .accrue(&mctx, &key, order_id, total)
                .map_err(|e| {
                    forge_contracts::capability::CapabilityError::new(
                        forge_contracts::capability::CapabilityErrorCode::Unknown,
                        e.to_string(),
                    )
                })?;

            if let Some(db) = &self.db {
                let plan = self
                    .service
                    .plan_for(&mctx, buyer_id.as_deref().unwrap_or("system"), total)
                    .unwrap_or_else(|_| forge_module_distribution_api::DistributionPlan {
                        buyer_id: buyer_id.clone().unwrap_or_default(),
                        total_cents: total,
                        commission_bps: forge_module_distribution_api::DEFAULT_BASE_BPS,
                    });
                pg::upsert_accrual(
                    db,
                    &id,
                    key.as_str(),
                    order_id,
                    total,
                    plan.commission_bps,
                    buyer_id.as_deref(),
                )
                .await
                .map_err(|e| {
                    forge_contracts::capability::CapabilityError::new(
                        forge_contracts::capability::CapabilityErrorCode::Unknown,
                        e,
                    )
                })?;
            }

            Ok(json!({ "accrual_id": id.as_str() }))
        })
    }
}

forge_kernel::forge_module_registration!(
    MODULE_ID,
    DistributionModule::catalog_descriptor,
    |ctx| {
        let exec = ctx.require::<forge_data::SharedExecutor>()?;
        // Prefer host-seeded shared service so mall/affiliate see the same instance.
        let service = if let Ok(shared) = ctx.require::<SharedDistributionService>() {
            // Reconstruct typed handle when host also seeded MemoryDistributionService.
            if let Ok(mem) = ctx.require::<MemoryDistributionService>() {
                mem
            } else {
                // Trait-only seed: wrap a fresh memory store (hooks still installable).
                let _ = shared;
                let mem = Arc::new(MemoryDistributionService::new());
                mem.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
                mem
            }
        } else if let Ok(mem) = ctx.require::<MemoryDistributionService>() {
            mem
        } else {
            let mem = Arc::new(MemoryDistributionService::new());
            mem.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
            mem
        };
        Ok(
            Arc::new(DistributionModule::from_service(service).with_db(Arc::clone(&exec.0)))
                as Arc<dyn Module>,
        )
    }
);

impl Module for DistributionModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        let service = Arc::clone(&self.service);
        let service_di = service.clone();
        registrar
            .services()
            .bind::<dyn DistributionService>(move || {
                Ok(Arc::clone(&service_di) as Arc<dyn DistributionService>)
            })
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let shared =
            SharedDistributionService(Arc::clone(&self.service) as Arc<dyn DistributionService>);
        registrar
            .services()
            .singleton::<SharedDistributionService>(move || Ok(shared.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;

        registrar.add_hook::<Arc<dyn DistributionHook>>(Arc::new(DefaultCommissionHook))?;

        let contrib = CapabilityContribution::try_new(
            ModuleId::new(MODULE_ID),
            Self::bindings(Arc::clone(&self.service), self.db.clone()),
        )
        .map_err(|e| ModuleError::Message(e.to_string()))?;
        registrar.contribute_merge(contrib, |dst, src| dst.merge(src))?;

        registrar.contribute_merge(Self::migration_contribution(), |dst, src| dst.merge(src))?;
        registrar.contribute_merge(
            MenuContribution::from_seeds(Self::menu_seeds()),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            PermissionContribution::from_codes([
                "distribution.plan.access",
                "distribution.plan.accrue",
                "distribution.plan.create",
                "distribution.plan.delete",
            ]),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            AdminResourceContribution::from_resources(vec![Self::resource_definition()]),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            RouterContribution::from_router(Self::routes()),
            |dst, src| dst.merge(src),
        )?;
        if let Some(db) = self.db.clone() {
            let provider = Self::build_provider(db);
            let provider_di = provider.clone();
            registrar
                .services()
                .bind_named::<dyn ResourceDataProvider>(
                    RESOURCE_ID,
                    move || Ok(provider_di.clone()),
                )
                .map_err(|e| ModuleError::Message(e.to_string()))?;
            registrar.contribute_merge(
                ResourceProviderContribution::single(RESOURCE_ID, provider),
                |dst, src| dst.merge(src),
            )?;
        }
        registrar.contribute_merge(
            UiSlotContribution::single(UiSlotSpec::new(
                "mall.order.detail",
                "biz.distribution.commission",
                10,
            )),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(Self::metric_contribution(), |dst, src| dst.merge(src))?;
        Ok(())
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let _ = &_ctx.module_id;
            Ok(())
        })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

/// Test helper: user ModuleContext.
pub fn test_user_ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("u1".into()),
            ..Identity::default()
        },
        tenant: None,
        trace_id: "t-dist".into(),
        actor: ActorKind::User,
    }
}

// Silence unused AccrualId import warning in some cfgs.
#[allow(dead_code)]
fn _accrual_id_marker(id: AccrualId) -> String {
    id.as_str().to_string()
}
