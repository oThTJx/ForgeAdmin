//! Distribution provider module (Plan 2 Task 4 / Task 29A product surface).

mod network;
#[cfg(feature = "postgres")]
mod network_pg;
mod network_routes;
mod pg;
mod service;
mod jobs;

pub use forge_module_distribution_api as api;
pub use network::MemoryMemberDistribution;
#[cfg(feature = "postgres")]
pub use network_pg::PgMemberDistribution;
pub use network_routes::{member_routes, protected_routes, DistributionHttpState};
pub use pg::{DISTRIBUTION_ACCRUAL_COLUMNS, DISTRIBUTION_ACCRUAL_SCHEMA_SQL};
pub use service::{DefaultCommissionHook, MemoryDistributionService};

use forge_admin_runtime::{
    button_seed, i18n_map, mount_resource_crud, AdminActionSpec, AdminFieldSpec,
    AdminResourceContribution, AdminResourceSpec, ColumnType, MenuContribution, MenuSeed,
    MigrationContribution, MigrationFragment, PermissionContribution, PermissionPolicy,
    ResourceDataProvider, ResourceProviderContribution, SharedAdmin, SharedAudit,
    TableResourceProvider,
};
use forge_analytics::{DescriptorOnlyHandler, MetricContribution};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_jobs::JobHandlerContribution;
use forge_contracts::admin::{ResourceViews, ViewKind, ViewSpec};
use forge_contracts::analytics::{LocalizedText, MetricAgg, MetricDescriptor, MetricUnit};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor, CapabilityInvoker,
    CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass, ModuleContextBridge,
};
use forge_data::Executor;
use forge_kernel::core::{ActorKind, Identity, ModuleContext, ModuleId};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleError, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_module_distribution_api::{
    DistributionHooks, DistributionService, DistributionSurface, MemberDistributionService,
    SharedDistributionService, SharedMemberDistribution, METRIC_COMMISSION, MODULE_ID,
};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub use forge_module_distribution_api::MODULE_ID as DISTRIBUTION_MODULE_ID;

pub const RESOURCE_ID: &str = "distribution.plan";
pub const COMPONENT_KEY: &str = "biz.distribution";
pub const ADMIN_ROUTE_PREFIX: &str = "/admin/distribution";
pub const TABLE_NAME: &str = "distribution_accrual";

/// Host / CI fixture: menu seeds for this module.
pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    DistributionModule::menu_seeds()
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    DISTRIBUTION_PERMISSION_CODES
        .iter()
        .map(|code| (*code).to_string())
        .collect()
}

/// Published permission catalogue for this Module.
pub const DISTRIBUTION_PERMISSION_CODES: &[&str] = &[
    "distribution.plan.access",
    "distribution.plan.accrue",
    "distribution.plan.create",
    "distribution.plan.delete",
    "distribution.access",
    "distribution.manage",
];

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
    network: Option<Arc<dyn MemberDistributionService>>,
    audit: SharedAudit,
    tenant_scoped: bool,
    member_enabled: bool,
}

impl DistributionModule {
    /// Demo / unit-test constructor (memory-only; no Admin CRUD provider).
    pub fn memory() -> Self {
        let service = Arc::new(MemoryDistributionService::new());
        service.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
        Self {
            service,
            db: None,
            network: None,
            audit: Arc::new(forge_admin_runtime::MemoryAuditLog::new()),
            tenant_scoped: false,
            member_enabled: false,
        }
    }

    /// Product host: reuse the shared memory service + optional Executor for PG.
    pub fn from_service(service: Arc<MemoryDistributionService>) -> Self {
        service.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
        Self {
            service,
            db: None,
            network: None,
            audit: Arc::new(forge_admin_runtime::MemoryAuditLog::new()),
            tenant_scoped: false,
            member_enabled: false,
        }
    }

    pub fn with_network(
        mut self,
        network: SharedMemberDistribution,
        audit: SharedAudit,
        tenant_scoped: bool,
        member_enabled: bool,
    ) -> Self {
        let service = network.0;
        service
            .install_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)))
            .expect("default distribution commission hook");
        self.network = Some(service);
        self.audit = audit;
        self.tenant_scoped = tenant_scoped;
        self.member_enabled = member_enabled;
        self
    }

    pub fn with_db(mut self, db: Arc<dyn Executor>) -> Self {
        self.db = Some(db);
        self
    }

    pub fn service(&self) -> Arc<MemoryDistributionService> {
        Arc::clone(&self.service)
    }

    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID).module_kind(forge_kernel::module::ModuleKind::Plugin)
            .try_version("0.2.0")
            .expect("0.2.0 semver")
            .hosted_by(["forge.module.mall"])
            .optionally_depends_on("forge.module.mall")
            .requires("commerce.order_settled")
            .requires("commerce.order_refunded")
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
            .description("Plan distribution for an order")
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
            .description("Accrue distribution credit")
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
                    "buyer_id".into(),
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
        let owner = MODULE_ID;
        let mut menus = vec![MenuSeed {
            id: "biz.distribution".into(),
            parent_id: Some("forge.app.mall".into()),
            title: "分销".into(),
            title_i18n: i18n_map("分销", "Distribution"),
            path: Some("/biz/distribution".into()),
            component_key: Some(COMPONENT_KEY.into()),
            permission: Some("distribution.access".into()),
            menu_type: "menu".into(),
            sort: 45,
            owner_id: owner.into(),
            icon: Some("ri:share-forward-line".into()),
            ..MenuSeed::default()
        }];
        menus.push(button_seed(
            "biz.distribution",
            "distribution.manage",
            "管理分销",
            "Manage distribution",
            1,
            owner,
        ));
        menus.push(button_seed(
            "biz.distribution",
            "distribution.plan.access",
            "查看分销计划",
            "View distribution plans",
            2,
            owner,
        ));
        menus.push(button_seed(
            "biz.distribution",
            "distribution.plan.create",
            "创建分销计划",
            "Create distribution plans",
            3,
            owner,
        ));
        menus.push(button_seed(
            "biz.distribution",
            "distribution.plan.delete",
            "删除分销计划",
            "Delete distribution plans",
            4,
            owner,
        ));
        menus.push(button_seed(
            "biz.distribution",
            "distribution.plan.accrue",
            "计提分销佣金",
            "Accrue distribution commission",
            5,
            owner,
        ));
        menus
    }

    fn migration_contribution() -> MigrationContribution {
        MigrationContribution::from_fragments(
            MODULE_ID,
            vec![MigrationFragment::new(
                1,
                "schema-baseline",
                DISTRIBUTION_ACCRUAL_SCHEMA_SQL,
            )],
        )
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
                DISTRIBUTION_ACCRUAL_COLUMNS.iter().copied(),
            )
            .with_column_types([
                ("total_cents", ColumnType::Int),
                ("commission_bps", ColumnType::Int),
            ]),
        )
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
                let tenant_id = mctx.tenant.as_ref().map(|t| t.as_str());
                pg::upsert_accrual(
                    db,
                    &id,
                    key.as_str(),
                    order_id,
                    total,
                    plan.commission_bps,
                    buyer_id.as_deref(),
                    tenant_id,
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

pub fn build(
    exec: forge_data::SharedExecutor,
    memory: Option<Arc<MemoryDistributionService>>,
    shared: Option<SharedDistributionService>,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    // Prefer host-seeded shared service so mall/affiliate see the same instance.
    let service = if let Some(mem) = memory {
        mem
    } else if let Some(shared) = shared {
        let _ = shared;
        let mem = Arc::new(MemoryDistributionService::new());
        mem.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
        mem
    } else {
        let mem = Arc::new(MemoryDistributionService::new());
        mem.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
        mem
    };
    Ok(Arc::new(
        DistributionModule::from_service(service).with_db(Arc::clone(&exec.0)),
    ))
}

impl Module for DistributionModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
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

impl ContributedModule for DistributionModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let capability = CapabilityContribution::try_new(
            ModuleId::new(MODULE_ID),
            Self::bindings(Arc::clone(&self.service), self.db.clone()),
        )
        .map_err(|e| ModuleError::Message(e.to_string()))?;
        let providers = self
            .db
            .clone()
            .map(|db| ResourceProviderContribution::single(RESOURCE_ID, Self::build_provider(db)))
            .unwrap_or_default();
        // CRUD HTTP is mounted by the host after AdminRuntime exists (SharedAdmin state).
        let mut contributions = ModuleContributions {
            migrations: Self::migration_contribution(),
            menus: MenuContribution::from_seeds(Self::menu_seeds()),
            permissions: PermissionContribution::from_codes(
                DISTRIBUTION_PERMISSION_CODES.iter().copied(),
            ),
            resources: AdminResourceContribution::from_resources(vec![Self::resource_definition()]),
            providers,
            metrics: Self::metric_contribution(),
            capabilities: vec![capability],
            ..ModuleContributions::default()
        };
        if let Some(network) = self.network.clone() {
            let mut jobs = JobHandlerContribution::single(
                jobs::AccrueOrderJob::definition(),
                Arc::new(jobs::AccrueOrderJob::new(network.clone())),
            );
            jobs.merge(JobHandlerContribution::single(
                jobs::ReverseOrderJob::definition(),
                Arc::new(jobs::ReverseOrderJob::new(network.clone())),
            ));
            contributions.jobs = jobs;
            let state = DistributionHttpState {
                service: network,
                audit: self.audit.clone(),
                tenant_scoped: self.tenant_scoped,
            };
            contributions.protected_routes = protected_routes(state.clone());
            if self.member_enabled {
                contributions.member_routes = member_routes(state);
            }
        }
        Ok(contributions)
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
