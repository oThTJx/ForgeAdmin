//! Payment Module persistence and orchestration.

mod admin_routes;
mod capabilities;
mod config;
mod config_scope;
mod jobs;
mod model;
mod rate_limit;
mod reconcile;
mod recovery;
mod routes_http;
mod schema;
mod service;
mod store;
mod webhooks;

/// Failure code for a provider-reported ABNORMAL refund. The refund is not
/// terminal: it still reserves capacity until the provider reports SUCCESS or
/// CLOSED, because a late SUCCESS would otherwise over-refund the attempt.
pub const REFUND_ABNORMAL_FAILURE_CODE: &str = "PAYMENT_REFUND_ABNORMAL";

/// Envelope tenant for a payment row. Payment rows are always tenant-owned, so
/// an invalid stored tenant fails closed instead of falling back (ADR-031 §7).
pub(crate) fn tenant_scope(
    tenant_id: &str,
) -> Result<forge_contracts::capability::TenantScope, forge_module_payment_api::PaymentError> {
    forge_contracts::capability::TenantScope::from_raw(Some(tenant_id))
        .map_err(forge_module_payment_api::PaymentError::Internal)
}

pub use admin_routes::{
    protected_route_catalog as payment_admin_route_catalog,
    protected_routes as payment_admin_routes, PaymentAdminState,
};
pub use config::{
    PaymentBindingRuntime, PaymentMethodRuntime, PaymentRuntime, PaymentRuntimeLoader,
    PaymentRuntimeSnapshot,
};
pub use config_scope::PaymentConfigScope;
pub use jobs::{
    settlement_job_enqueue_event, PaymentReconcileJob, PaymentRecoveryJob, PaymentRefundJob,
    PaymentSettlementJob, JOB_PAYMENT_RECONCILE, JOB_PAYMENT_RECOVER, JOB_PAYMENT_REFUND,
    JOB_PAYMENT_SETTLED,
};
pub use model::{
    PaymentAttemptRecord, PaymentBindingRecord, PaymentMethodRecord, PaymentNotificationRecord,
    PaymentRefundRecord,
};
#[cfg(feature = "postgres")]
pub use rate_limit::PgPaymentRateLimiter;
pub use rate_limit::{MemoryPaymentRateLimiter, PaymentRateLimiter, PaymentRateLimits};
pub use reconcile::{PaymentReconciler, ReconcileResult};
pub use recovery::{PaymentRecovery, RecoveryReport};
pub use routes_http::{
    member_route_catalog as payment_member_route_catalog, member_routes as payment_member_routes,
    public_route_catalog as payment_public_route_catalog, public_routes as payment_public_routes,
    PaymentHttpState,
};
pub use schema::payment_migration_fragments;
pub use service::{
    DefaultPaymentService, PaymentClock, PaymentIdGenerator, SystemPaymentClock,
    UuidPaymentIdGenerator,
};
#[cfg(feature = "postgres")]
pub use store::PgPaymentStore;
pub use store::{
    AttemptTransition, CreateAttemptResult, CreateNotificationResult, MemoryPaymentStore,
    PaymentAttempts, PaymentBindings, PaymentHealth, PaymentNotifications, PaymentRefunds,
    PaymentReporting, PaymentStore,
};
pub use webhooks::PaymentWebhookService;

use forge_admin_runtime::{
    MenuSurface,
    button_seed, i18n_map, MenuContribution, MenuSeed, MigrationContribution,
    PermissionContribution, SharedAudit,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_jobs::JobHandlerContribution;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_module_payment_api::{
    PaymentOperatorService, PaymentPayerLink, PaymentService, SettlementSinkRegistry,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.payment";

#[derive(Clone)]
pub struct PaymentModuleRuntime {
    pub store: Arc<dyn PaymentStore>,
    pub runtime: Arc<PaymentRuntime>,
    pub loader: Arc<PaymentRuntimeLoader>,
    pub reconciler: Arc<PaymentReconciler>,
    pub recovery: Arc<PaymentRecovery>,
    pub jobs: Arc<dyn forge_jobs::JobQueue>,
    pub service: Arc<dyn PaymentService>,
    pub operator: Arc<dyn PaymentOperatorService>,
    pub webhooks: Arc<PaymentWebhookService>,
    pub payer_link: Arc<dyn PaymentPayerLink>,
    pub sinks: Arc<SettlementSinkRegistry>,
    pub audit: SharedAudit,
    pub tenant_scoped: bool,
}

#[derive(Clone)]
pub struct PaymentAssembleSlots {
    pub runtime: PaymentModuleRuntime,
}

pub struct PaymentModule {
    runtime: PaymentModuleRuntime,
}

impl PaymentModule {
    pub fn new(runtime: PaymentModuleRuntime) -> Self {
        Self { runtime }
    }

    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .module_kind(forge_kernel::module::ModuleKind::Hosted)
            .hosted_by(["forge.module.system", "forge.module.mall"])
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("payments")
            .provides("jobs.payments")
            .requires("integrations.vault")
            .requires("jobs.queue")
            .requires("platform.secrets")
            .requires("payer.auth")
    }

    fn menus() -> Vec<MenuSeed> {
        let owner = MODULE_ID;
        vec![
            MenuSeed {
                id: "system.infra.payment".into(),
                parent_id: Some("system.infra".into()),
                title: "支付配置".into(),
                title_i18n: i18n_map("支付配置", "Payment configuration"),
                path: Some("/system/infra/payment".into()),
                component_key: Some("system.infra.payment".into()),
                permission: Some("payment.access".into()),
                menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
                sort: 5,
                owner_id: owner.into(),
                icon: Some("ri:bank-card-line".into()),
                ..MenuSeed::default()
            },
            MenuSeed {
                id: "system.infra.payment.operations".into(),
                parent_id: Some("system.infra".into()),
                title: "支付运营".into(),
                title_i18n: i18n_map("支付运营", "Payment operations"),
                path: Some("/system/infra/payment/operations".into()),
                component_key: Some("system.infra.payment.operations".into()),
                permission: Some("payment.access".into()),
                menu_type: "menu".into(),
                surface: Some(MenuSurface::Control),
                sort: 6,
                owner_id: owner.into(),
                icon: Some("ri:bar-chart-box-line".into()),
                ..MenuSeed::default()
            },
            MenuSeed {
                id: "biz.payment".into(),
                parent_id: None,
                title: "支付配置".into(),
                title_i18n: i18n_map("支付配置", "Payment configuration"),
                path: Some("/biz/payment".into()),
                component_key: Some("system.infra.payment".into()),
                permission: Some("payment.access".into()),
                menu_type: "menu".into(),
                surface: Some(MenuSurface::Capability),
                sort: 47,
                owner_id: owner.into(),
                icon: Some("ri:bank-card-line".into()),
                ..MenuSeed::default()
            },
            MenuSeed {
                id: "button:biz.payment.update".into(),
                parent_id: Some("biz.payment".into()),
                title: "更新支付配置".into(),
                title_i18n: i18n_map("更新支付配置", "Update payment configuration"),
                menu_type: "button".into(),
                surface: Some(MenuSurface::Capability),
                permission: Some("payment.update".into()),
                sort: 1,
                owner_id: owner.into(),
                visible: false,
                keep_alive: false,
                always_show: false,
                ..MenuSeed::default()
            },
            button_seed(
                "system.infra.payment.operations",
                "payment.create",
                "发起支付",
                "Create payment",
                1,
                owner,
                MenuSurface::Control,
            ),
            button_seed(
                "system.infra.payment.operations",
                "payment.close",
                "关闭支付",
                "Close payment",
                2,
                owner,
                MenuSurface::Control,
            ),
            button_seed(
                "system.infra.payment.operations",
                "payment.update",
                "更新支付",
                "Update payment",
                3,
                owner,
                MenuSurface::Control,
            ),
            button_seed(
                "system.infra.payment.operations",
                "payment.query",
                "查询支付",
                "Query payment",
                4,
                owner,
                MenuSurface::Control,
            ),
            button_seed(
                "system.infra.payment.operations",
                "payment.refund",
                "发起退款",
                "Refund payment",
                5,
                owner,
                MenuSurface::Control,
            ),
            button_seed(
                "system.infra.payment.operations",
                "payment.reconcile",
                "对账",
                "Reconcile payments",
                6,
                owner,
                MenuSurface::Control,
            ),
            button_seed(
                "system.infra.payment.operations",
                "payment.notification.redrive",
                "重投支付通知",
                "Redrive payment notification",
                7,
                owner,
                MenuSurface::Control,
            ),
        ]
    }

    fn permissions() -> Vec<&'static str> {
        vec![
            "payment.access",
            "payment.create",
            "payment.close",
            "payment.update",
            "payment.query",
            "payment.refund",
            "payment.reconcile",
            "payment.notification.redrive",
        ]
    }

    /// Permission codes contributed by this Module (host fixtures / coverage tests).
    pub fn contributed_permission_codes() -> Vec<String> {
        Self::permissions()
            .into_iter()
            .map(str::to_string)
            .collect()
    }
}

pub fn build(slots: PaymentAssembleSlots) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(PaymentModule::new(slots.runtime)))
}

/// Permission codes contributed by this Module (Host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    PaymentModule::contributed_permission_codes()
}

/// Menu seeds contributed by this Module (Host fixtures / coverage tests).
pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    PaymentModule::menus()
}

impl Module for PaymentModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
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

impl ContributedModule for PaymentModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let http_state = routes_http::PaymentHttpState {
            service: self.runtime.service.clone(),
            webhooks: self.runtime.webhooks.clone(),
        };
        let mut jobs = JobHandlerContribution::single(
            PaymentSettlementJob::definition(),
            Arc::new(PaymentSettlementJob::new(self.runtime.sinks.clone())),
        );
        jobs.merge(JobHandlerContribution::single(
            PaymentReconcileJob::definition(),
            Arc::new(PaymentReconcileJob::new(self.runtime.reconciler.clone())),
        ));
        jobs.merge(JobHandlerContribution::single(
            PaymentRefundJob::definition(),
            Arc::new(PaymentRefundJob::new(self.runtime.reconciler.clone())),
        ));
        jobs.merge(JobHandlerContribution::single(
            PaymentRecoveryJob::definition(),
            Arc::new(PaymentRecoveryJob::new(self.runtime.recovery.clone())),
        ));
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(
                MODULE_ID,
                payment_migration_fragments(),
            ),
            menus: MenuContribution::from_seeds(Self::menus()),
            permissions: PermissionContribution::from_codes(Self::permissions()),
            jobs,
            capabilities: vec![capabilities::contribution(&self.runtime)
                .map_err(|error| forge_kernel::module::ModuleError::Message(error.to_string()))?],
            public_routes: routes_http::public_routes(http_state.clone()),
            member_routes: routes_http::member_routes(http_state),
            protected_routes: payment_admin_routes(PaymentAdminState {
                store: self.runtime.store.clone(),
                runtime: self.runtime.runtime.clone(),
                loader: self.runtime.loader.clone(),
                reconciler: self.runtime.reconciler.clone(),
                jobs: self.runtime.jobs.clone(),
                operator: self.runtime.operator.clone(),
                audit: self.runtime.audit.clone(),
                clock: Arc::new(crate::SystemPaymentClock),
                tenant_scoped: self.runtime.tenant_scoped,
            }),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec![
                        "/admin/payment-attempts".into(),
                        "/admin/payment-bindings".into(),
                        "/admin/payment-health".into(),
                        "/admin/payment-methods".into(),
                        "/admin/payment-notifications".into(),
                        "/admin/payment-refunds".into(),
                        "/admin/payment-report".into(),
                    ],
                }],
            },
            ..ModuleContributions::default()
        })
    }
}

/// Module-level migration fragments (uniform registry entry point).
pub fn migration_fragments() -> Vec<forge_admin_runtime::MigrationFragment> {
    payment_migration_fragments()
}
