//! Payment Module persistence and orchestration.

mod admin_routes;
mod capabilities;
mod config;
mod jobs;
mod model;
mod reconcile;
mod recovery;
mod routes_member;
mod schema;
mod service;
mod store;
mod webhooks;

pub use admin_routes::{
    protected_route_catalog as payment_admin_route_catalog,
    protected_routes as payment_admin_routes, PaymentAdminState,
};
pub use config::{
    PaymentBindingRuntime, PaymentMethodRuntime, PaymentRuntime, PaymentRuntimeLoader,
    PaymentRuntimeSnapshot,
};
pub use jobs::{
    PaymentReconcileJob, PaymentRecoveryJob, PaymentRefundJob, PaymentSettlementJob,
    JOB_PAYMENT_RECONCILE, JOB_PAYMENT_RECOVER, JOB_PAYMENT_REFUND, JOB_PAYMENT_SETTLED,
};
pub use model::{
    PaymentAttemptRecord, PaymentBindingRecord, PaymentMethodRecord, PaymentNotificationRecord,
    PaymentRefundRecord,
};
pub use reconcile::{PaymentReconciler, ReconcileResult};
pub use recovery::{PaymentRecovery, RecoveryReport};
pub use routes_member::{
    public_route_catalog as payment_public_route_catalog, public_routes as payment_public_routes,
    PaymentPublicState,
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
    PaymentStore,
};
pub use webhooks::PaymentWebhookService;

use forge_admin_runtime::{
    i18n_map, MenuContribution, MenuSeed, MigrationContribution, PermissionContribution,
    SharedAudit,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_jobs::JobHandlerContribution;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_module_payment_api::{PaymentPayerAuth, PaymentService, SettlementSinkRegistry};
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
    pub webhooks: Arc<PaymentWebhookService>,
    pub payer_auth: Arc<dyn PaymentPayerAuth>,
    pub sinks: Arc<SettlementSinkRegistry>,
    pub audit: SharedAudit,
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
                sort: 5,
                owner_id: MODULE_ID.into(),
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
                sort: 6,
                owner_id: MODULE_ID.into(),
                icon: Some("ri:bar-chart-box-line".into()),
                ..MenuSeed::default()
            },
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
}

pub fn build(slots: PaymentAssembleSlots) -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(PaymentModule::new(slots.runtime)))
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
        let _ = &self.runtime;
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
            public_routes: routes_member::public_routes(PaymentPublicState {
                service: self.runtime.service.clone(),
                webhooks: self.runtime.webhooks.clone(),
                payer_auth: self.runtime.payer_auth.clone(),
            }),
            protected_routes: payment_admin_routes(PaymentAdminState {
                store: self.runtime.store.clone(),
                runtime: self.runtime.runtime.clone(),
                loader: self.runtime.loader.clone(),
                reconciler: self.runtime.reconciler.clone(),
                jobs: self.runtime.jobs.clone(),
                audit: self.runtime.audit.clone(),
            }),
            ..ModuleContributions::default()
        })
    }
}
