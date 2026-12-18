use forge_admin_runtime::MemoryAuditLog;
use forge_assembly::ContributedModule;
use forge_jobs::{JobQueue, MemoryJobQueue};
use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationCatalog, IntegrationFuture,
    IntegrationSnapshot,
};
use forge_module_payment::{
    MemoryPaymentStore, PaymentClock, PaymentIdGenerator, PaymentModule, PaymentModuleRuntime,
    PaymentReconciler, PaymentRecovery, PaymentRuntime, PaymentRuntimeLoader,
    PaymentWebhookService,
};
use forge_module_payment_api::{
    ClientContext, CreatePaymentInput, CreateRefundInput, OperatorRefundOutcome,
    PaymentAttemptDetail, PaymentAttemptId, PaymentAttemptView, PaymentFuture, PaymentMethodView,
    PaymentOperatorService, PaymentPayerLink, PaymentPrincipal, PaymentRefundDetail,
    PaymentRefundId, PaymentRefundView, PaymentResult, PaymentService, SettlementSinkRegistry,
};
use std::sync::Arc;

struct Catalog;
impl IntegrationCatalog for Catalog {
    fn load_snapshot<'a>(
        &'a self,
        _scope: forge_module_integrations_api::IntegrationScope,
    ) -> IntegrationFuture<'a, IntegrationSnapshot> {
        Box::pin(async { Ok(IntegrationSnapshot::default()) })
    }

    fn load_application<'a>(
        &'a self,
        _id: &'a ApplicationId,
    ) -> IntegrationFuture<'a, Option<IntegrationApplication>> {
        Box::pin(async { Ok(None) })
    }
}

struct Clock;
impl PaymentClock for Clock {
    fn now_unix(&self) -> u64 {
        1
    }
}

struct Ids;
impl PaymentIdGenerator for Ids {
    fn next_id(&self, prefix: &str) -> String {
        format!("{prefix}_1")
    }
}

struct PayerLink;
impl PaymentPayerLink for PayerLink {}

struct Service;
impl PaymentService for Service {
    fn list_payment_methods<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _client: &'a ClientContext,
    ) -> PaymentFuture<'a, Vec<PaymentMethodView>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn create_payment<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _input: CreatePaymentInput,
    ) -> PaymentFuture<'a, PaymentResult> {
        Box::pin(async {
            Err(forge_module_payment_api::PaymentError::Internal(
                "test".into(),
            ))
        })
    }

    fn query_payment<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptView> {
        Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
    }

    fn close_payment<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptView> {
        Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
    }

    fn refund<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _input: CreateRefundInput,
    ) -> PaymentFuture<'a, PaymentRefundView> {
        Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
    }

    fn query_refund<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        _refund_id: &'a PaymentRefundId,
    ) -> PaymentFuture<'a, PaymentRefundView> {
        Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
    }
}

struct Operator;
impl PaymentOperatorService for Operator {
    fn attempt_detail<'a>(
        &'a self,
        _tenant_id: &'a str,
        _attempt_id: &'a PaymentAttemptId,
    ) -> PaymentFuture<'a, PaymentAttemptDetail> {
        Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
    }

    fn refund_as_operator<'a>(
        &'a self,
        _tenant_id: &'a str,
        _input: CreateRefundInput,
    ) -> PaymentFuture<'a, OperatorRefundOutcome> {
        Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
    }

    fn refund_detail<'a>(
        &'a self,
        _tenant_id: &'a str,
        _refund_id: &'a PaymentRefundId,
    ) -> PaymentFuture<'a, PaymentRefundDetail> {
        Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
    }

    fn refund_late_capture<'a>(
        &'a self,
        _tenant_id: &'a str,
        _input: CreateRefundInput,
    ) -> PaymentFuture<'a, OperatorRefundOutcome> {
        Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
    }
}

#[test]
fn module_contributes_atomic_payment_capabilities() {
    let store = Arc::new(MemoryPaymentStore::new());
    let runtime = Arc::new(PaymentRuntime::empty());
    let payer_link = Arc::new(PayerLink);
    let reconciler = Arc::new(PaymentReconciler::new(store.clone(), runtime.clone()));
    let jobs = Arc::new(MemoryJobQueue::new());
    let recovery = Arc::new(PaymentRecovery::new(store.clone(), jobs.clone()));
    let module = PaymentModule::new(PaymentModuleRuntime {
        store: store.clone(),
        runtime: runtime.clone(),
        loader: Arc::new(PaymentRuntimeLoader::new(
            store.clone(),
            Arc::new(Catalog),
            Arc::new(
                forge_module_payment_api::PaymentProviderFactoryRegistry::new(Vec::new()).unwrap(),
            ),
        )),
        reconciler,
        recovery,
        jobs: jobs as Arc<dyn JobQueue>,
        service: Arc::new(Service),
        operator: Arc::new(Operator),
        webhooks: Arc::new(PaymentWebhookService::new(
            store.clone(),
            runtime,
            Arc::new(Clock),
            Arc::new(Ids),
        )),
        payer_link,
        sinks: Arc::new(SettlementSinkRegistry::default()),
        audit: MemoryAuditLog::shared(),
        tenant_scoped: false,
    });
    let contributions = module.contribute().unwrap();
    let ids: Vec<_> = contributions
        .capabilities
        .iter()
        .flat_map(|contribution| contribution.entries())
        .map(|entry| entry.binding.descriptor().id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "payment.create",
            "payment.query",
            "payment.close",
            "payment.refund",
            "payment.reconcile",
        ]
    );
    assert_eq!(contributions.jobs.entries.len(), 4);
}
