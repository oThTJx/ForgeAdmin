//! Distribution provider module (Plan 2 Task 4).

mod pg;
mod service;

pub use forge_module_distribution_api as api;
pub use pg::DISTRIBUTION_ACCRUAL_SCHEMA_SQL;
pub use service::{DefaultCommissionHook, MemoryDistributionService};

use forge_admin_runtime::{
    i18n_map, AdminFieldSpec, AdminResourceContribution, AdminResourceSpec, MenuContribution,
    MenuSeed, MigrationContribution, MigrationFragment, PermissionContribution, UiSlotContribution,
    UiSlotSpec,
};
use forge_analytics::{DescriptorOnlyHandler, MetricContribution};
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_contracts::analytics::{LocalizedText, MetricAgg, MetricDescriptor, MetricUnit};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor, CapabilityInvoker,
    CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass, ModuleContextBridge,
};
use forge_kernel::core::{ActorKind, Identity, ModuleContext, ModuleId};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleError, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_kernel::module::ContributionRegistry;
use forge_module_distribution_api::{
    assert_unique_hook_codes, DistributionHook, DistributionHooks, DistributionService,
    DistributionSurface, METRIC_COMMISSION, MODULE_ID,
};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub use forge_module_distribution_api::MODULE_ID as DISTRIBUTION_MODULE_ID;

const RESOURCE_ID: &str = "distribution.plan";

/// Capability surface list (conformance: every id must have a binding).
pub struct DistributionModuleSurface;

impl DistributionSurface for DistributionModuleSurface {
    fn capability_ids() -> &'static [&'static str] {
        &["distribution.plan_for", "distribution.accrue"]
    }
}

pub struct DistributionModule {
    service: Arc<MemoryDistributionService>,
}

impl DistributionModule {
    pub fn memory() -> Self {
        let service = Arc::new(MemoryDistributionService::new());
        // Pure default hook until initialize can read the merged HookSet (Task 6).
        service.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
        Self { service }
    }

    pub fn service(&self) -> Arc<MemoryDistributionService> {
        Arc::clone(&self.service)
    }

    /// Apply merged `HookSet<Arc<dyn DistributionHook>>` from contributions.
    ///
    /// Call after `ModuleAppBuilder::build` / register (hooks are contributed during
    /// `register`, before `initialize`). Duplicate hook codes fail closed.
    pub fn install_contribution_hooks(
        service: &MemoryDistributionService,
        contributions: &ContributionRegistry,
    ) -> ModuleResult<()> {
        let hooks = contributions
            .get::<DistributionHooks>()
            .cloned()
            .unwrap_or_default();
        assert_unique_hook_codes(&hooks)
            .map_err(|e| ModuleError::Message(e.to_string()))?;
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

    fn bindings(service: Arc<MemoryDistributionService>) -> Vec<CapabilityBinding> {
        let plan_svc = Arc::clone(&service);
        let accrue_svc = Arc::clone(&service);
        vec![
            CapabilityBinding::new(
                Self::plan_descriptor(),
                Arc::new(PlanInvoker { service: plan_svc }),
            ),
            CapabilityBinding::new(
                Self::accrue_descriptor(),
                Arc::new(AccrueInvoker {
                    service: accrue_svc,
                }),
            ),
        ]
    }

    pub fn resource_definition() -> AdminResourceSpec {
        let mut spec = AdminResourceSpec::new(RESOURCE_ID, "distribution.plan.access")
            .owner(MODULE_ID)
            .entries(["admin"])
            .field(AdminFieldSpec::text("id").required().read_only())
            .field(AdminFieldSpec::text("order_id").required())
            .field(AdminFieldSpec::int("total_cents"))
            .field(AdminFieldSpec::int("commission_bps").read_only());
        spec.views = ResourceViews {
            list: ViewSpec {
                kind: ViewKind::List,
                enabled: true,
                component_key: Some("biz.distribution".into()),
                fields: vec![
                    "id".into(),
                    "order_id".into(),
                    "total_cents".into(),
                    "commission_bps".into(),
                ],
                labels: None,
            },
            create: ViewSpec {
                kind: ViewKind::Create,
                enabled: false,
                component_key: None,
                fields: vec![],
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
                    "order_id".into(),
                    "total_cents".into(),
                    "commission_bps".into(),
                ],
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
            component_key: Some("biz.distribution".into()),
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
            source: "distribution_accrual".into(),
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
        MetricContribution::new(metrics.clone(), Arc::new(DescriptorOnlyHandler::new(metrics)))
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
            dyn Future<
                    Output = Result<Value, forge_contracts::capability::CapabilityError>,
                > + Send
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
}

impl CapabilityInvoker for AccrueInvoker {
    fn invoke<'a>(
        &'a self,
        ctx: forge_contracts::capability::CapabilityInvokeContext,
        input: Value,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Result<Value, forge_contracts::capability::CapabilityError>,
                > + Send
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
            let order_id = input
                .get("order_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let total = input
                .get("total_cents")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            match self.service.accrue(&mctx, &key, order_id, total) {
                Ok(id) => Ok(json!({ "accrual_id": id.as_str() })),
                Err(e) => Err(forge_contracts::capability::CapabilityError::new(
                    forge_contracts::capability::CapabilityErrorCode::Unknown,
                    e.to_string(),
                )),
            }
        })
    }
}

forge_kernel::forge_module_registration!(
    MODULE_ID,
    DistributionModule::catalog_descriptor,
    |_ctx| Ok(Arc::new(DistributionModule::memory()) as Arc<dyn Module>)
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

        registrar.add_hook::<Arc<dyn DistributionHook>>(Arc::new(DefaultCommissionHook))?;

        let contrib = CapabilityContribution::try_new(
            ModuleId::new(MODULE_ID),
            Self::bindings(Arc::clone(&self.service)),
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
            ]),
            |dst, src| dst.merge(src),
        )?;
        registrar.contribute_merge(
            AdminResourceContribution::from_resources(vec![Self::resource_definition()]),
            |dst, src| dst.merge(src),
        )?;
        // Commission tab mounts into mall order detail when distribution is linked.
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
            // Hooks are pure and collected during register; default hook is applied
            // in `memory()`. Affiliate (Task 6) merges additional HookSet items before start.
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
