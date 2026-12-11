use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use forge_module_payment::{
    MemoryPaymentStore, PaymentAttemptRecord, PaymentBindingRecord, PaymentBindingRuntime,
    PaymentClock, PaymentMethodRecord, PaymentMethodRuntime, PaymentReconciler, PaymentRuntime,
    PaymentRuntimeSnapshot, PaymentStore,
};
use forge_module_payment_api::{
    AdapterCapabilities, PaymentAdapter, PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId,
    PaymentContext, PaymentError, PaymentFuture, PaymentMethodId, PaymentNotificationVerifier,
    PaymentQuery, PaymentQueryResult, PaymentScene, RawNotification, VerifiedNotification,
};
use std::sync::Arc;

struct FixedClock;

impl PaymentClock for FixedClock {
    fn now_unix(&self) -> u64 {
        200
    }
}

struct QueryAdapter {
    amount_minor: Option<i64>,
    currency: Option<String>,
    status: PaymentAttemptStatus,
}

impl PaymentAdapter for QueryAdapter {
    fn scene(&self) -> PaymentScene {
        PaymentScene::WechatNative
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            create_order: false,
            query_order: true,
            verify_notification: false,
            close_order: false,
            create_refund: false,
            query_refund: false,
        }
    }

    fn query_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a PaymentQuery,
    ) -> PaymentFuture<'a, PaymentQueryResult> {
        Box::pin(async move {
            Ok(PaymentQueryResult {
                provider_trade_no: Some("wx-trade-1".into()),
                amount_minor: self.amount_minor,
                currency: self.currency.clone(),
                status: self.status,
                trade_state: if self.status == PaymentAttemptStatus::Paid {
                    "SUCCESS".into()
                } else {
                    "UNKNOWN".into()
                },
            })
        })
    }
}

struct NoopVerifier;

impl PaymentNotificationVerifier for NoopVerifier {
    fn provider(&self) -> ProviderKey {
        ProviderKey::wechat()
    }

    fn verify_notification<'a>(
        &'a self,
        _context: &'a forge_module_payment_api::NotificationContext,
        _raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        Box::pin(async { Err(PaymentError::SignatureInvalid("noop".into())) })
    }
}

fn application() -> IntegrationApplication {
    IntegrationApplication {
        id: ApplicationId::new("app-1"),
        tenant_id: "acme".into(),
        connection_id: "conn-app".into(),
        provider: ProviderKey::wechat(),
        app_type: IntegrationApplicationType::WechatMiniProgram,
        app_id: "wx-app".into(),
        display_name: "Application".into(),
        enabled: true,
        config_version: 1,
    }
}

fn merchant() -> MerchantCredential {
    MerchantCredential {
        id: MerchantCredentialId::new("merchant-1"),
        tenant_id: "acme".into(),
        connection_id: "conn-merchant".into(),
        provider: ProviderKey::wechat(),
        merchant_id: "mch-1".into(),
        display_name: "Merchant".into(),
        enabled: true,
        config_version: 1,
    }
}

fn binding() -> PaymentBindingRecord {
    PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "binding-public-1".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    }
}

fn method() -> PaymentMethodRecord {
    PaymentMethodRecord {
        id: PaymentMethodId::new("pm-1"),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "Native".into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    }
}

fn attempt() -> PaymentAttemptRecord {
    PaymentAttemptRecord {
        id: PaymentAttemptId::new("pay-1"),
        tenant_id: "acme".into(),
        method_id: PaymentMethodId::new("pm-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        binding_id: PaymentBindingId::new("binding-1"),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        merchant_key_version_id: "merchant-1:1".into(),
        config_version: 1,
        source: "orders".into(),
        payable_id: "order-1".into(),
        out_trade_no: "trade-1".into(),
        amount_minor: 100,
        currency: "CNY".into(),
        status: PaymentAttemptStatus::Unknown,
        idempotency_key: "idem-1".into(),
        request_sha256: "hash-1".into(),
        provider_trade_no: None,
        client_action_json: None,
        failure_code: None,
        failure_message: None,
        expires_at_unix: None,
        paid_at_unix: None,
        created_at_unix: 1,
        updated_at_unix: 1,
    }
}

async fn fixture(
    amount_minor: Option<i64>,
    currency: Option<&str>,
    status: PaymentAttemptStatus,
) -> (Arc<MemoryPaymentStore>, PaymentReconciler, PaymentRuntime) {
    let store = Arc::new(MemoryPaymentStore::new());
    store.upsert_binding(binding()).await.unwrap();
    store.upsert_method(method()).await.unwrap();
    store.create_attempt(attempt()).await.unwrap();
    let app = application();
    let merchant = merchant();
    let runtime = PaymentRuntime::empty();
    runtime
        .replace(PaymentRuntimeSnapshot::candidate(
            1,
            "acme",
            vec![PaymentMethodRuntime {
                method: method(),
                binding: binding(),
                context: PaymentContext {
                    tenant_id: "acme".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "binding-public-1".into(),
                    provider: ProviderKey::wechat(),
                    scene: PaymentScene::WechatNative,
                    application: app.clone(),
                    merchant: merchant.clone(),
                    merchant_key_version_id: "merchant-1:1".into(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                adapter: Arc::new(QueryAdapter {
                    amount_minor,
                    currency: currency.map(str::to_string),
                    status,
                }),
            }],
            vec![PaymentBindingRuntime {
                binding: binding(),
                context: forge_module_payment_api::NotificationContext {
                    tenant_id: "acme".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "binding-public-1".into(),
                    provider: ProviderKey::wechat(),
                    application: app,
                    merchant,
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                verifier: Arc::new(NoopVerifier),
            }],
        ))
        .await
        .unwrap();
    let reconciler = PaymentReconciler::with_clock(
        store.clone(),
        Arc::new(runtime.clone()),
        Arc::new(FixedClock),
    );
    (store, reconciler, runtime)
}

#[tokio::test]
async fn unknown_attempt_is_paid_and_settlement_is_enqueued_once() {
    let (store, reconciler, _) = fixture(Some(100), Some("CNY"), PaymentAttemptStatus::Paid).await;
    let result = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap();
    assert_eq!(result.attempt.status, PaymentAttemptStatus::Paid);
    assert_eq!(result.attempt.updated_at_unix, 200);
    let events = store.outbox_events().await;
    assert_eq!(events.len(), 2);
    assert!(events.iter().any(|e| e.name == "payment.settled"));
    let enqueue = events
        .iter()
        .find(|e| e.name == forge_jobs::TOPIC_JOB_ENQUEUE_REQUESTED)
        .expect("job.enqueue_requested");
    let request = forge_jobs::parse_enqueue_request(enqueue).unwrap();
    assert_eq!(request.name, forge_module_payment::JOB_PAYMENT_SETTLED);
    assert!(request.unique_key.starts_with("payment.settled:"));
}

#[tokio::test]
async fn query_amount_mismatch_does_not_settle() {
    let (store, reconciler, _) = fixture(Some(99), Some("CNY"), PaymentAttemptStatus::Paid).await;
    let err = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_AMOUNT_MISMATCH");
    assert!(store.outbox_events().await.is_empty());
    assert_eq!(
        store
            .get_attempt("acme", &PaymentAttemptId::new("pay-1"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Unknown
    );
}

#[tokio::test]
async fn query_missing_currency_does_not_settle() {
    let (store, reconciler, _) = fixture(Some(100), None, PaymentAttemptStatus::Paid).await;
    let err = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_AMOUNT_MISMATCH");
    assert!(store.outbox_events().await.is_empty());
}
