use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use forge_module_payment::{
    MemoryPaymentStore, PaymentAttemptRecord, PaymentBindingRecord, PaymentBindingRuntime,
    PaymentClock, PaymentConfigScope, PaymentMethodRecord, PaymentMethodRuntime, PaymentReconciler,
    PaymentRuntime, PaymentRuntimeSnapshot,
};
use forge_module_payment_api::{
    AdapterCapabilities, PaymentAdapter, PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId,
    PaymentClose, PaymentContext, PaymentError, PaymentFuture, PaymentMethodId,
    PaymentNotificationVerifier, PaymentQuery, PaymentQueryResult, PaymentScene, RawNotification,
    VerifiedNotification,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct ClockAt(u64);

impl PaymentClock for ClockAt {
    fn now_unix(&self) -> u64 {
        self.0
    }
}

struct QueryAdapter {
    amount_minor: Option<i64>,
    currency: Option<String>,
    status: PaymentAttemptStatus,
    close_calls: Arc<AtomicUsize>,
    close_error: Option<PaymentError>,
    query_error: Option<PaymentError>,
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
            close_order: true,
            create_refund: false,
            query_refund: false,
        }
    }

    fn query_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a PaymentQuery,
    ) -> PaymentFuture<'a, PaymentQueryResult> {
        let error = self.query_error.clone();
        let amount_minor = self.amount_minor;
        let currency = self.currency.clone();
        let status = self.status;
        Box::pin(async move {
            if let Some(error) = error {
                return Err(error);
            }
            Ok(PaymentQueryResult {
                provider_trade_no: Some("wx-trade-1".into()),
                amount_minor,
                currency,
                status,
                trade_state: if status == PaymentAttemptStatus::Paid {
                    "SUCCESS".into()
                } else {
                    "UNKNOWN".into()
                },
            })
        })
    }

    fn close_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a PaymentClose,
    ) -> PaymentFuture<'a, ()> {
        self.close_calls.fetch_add(1, Ordering::SeqCst);
        let error = self.close_error.clone();
        Box::pin(async move {
            if let Some(error) = error {
                return Err(error);
            }
            Ok(())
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
    attempt_with_expiry(PaymentAttemptStatus::Unknown, None)
}

fn attempt_with_expiry(
    status: PaymentAttemptStatus,
    expires_at_unix: Option<u64>,
) -> PaymentAttemptRecord {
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
        status,
        idempotency_key: "idem-1".into(),
        request_sha256: "hash-1".into(),
        provider_trade_no: None,
        client_action_json: None,
        failure_code: None,
        failure_message: None,
        expires_at_unix,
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
    fixture_with(
        amount_minor,
        currency,
        status,
        attempt(),
        None,
        Arc::new(AtomicUsize::new(0)),
    )
    .await
}

async fn fixture_with(
    amount_minor: Option<i64>,
    currency: Option<&str>,
    status: PaymentAttemptStatus,
    attempt: PaymentAttemptRecord,
    close_error: Option<PaymentError>,
    close_calls: Arc<AtomicUsize>,
) -> (Arc<MemoryPaymentStore>, PaymentReconciler, PaymentRuntime) {
    fixture_full(
        amount_minor,
        currency,
        status,
        attempt,
        close_error,
        close_calls,
        None,
    )
    .await
}

async fn fixture_full(
    amount_minor: Option<i64>,
    currency: Option<&str>,
    status: PaymentAttemptStatus,
    attempt: PaymentAttemptRecord,
    close_error: Option<PaymentError>,
    close_calls: Arc<AtomicUsize>,
    query_error: Option<PaymentError>,
) -> (Arc<MemoryPaymentStore>, PaymentReconciler, PaymentRuntime) {
    fixture_at(
        amount_minor,
        currency,
        status,
        attempt,
        close_error,
        close_calls,
        query_error,
        200,
    )
    .await
}

async fn fixture_at(
    amount_minor: Option<i64>,
    currency: Option<&str>,
    status: PaymentAttemptStatus,
    attempt: PaymentAttemptRecord,
    close_error: Option<PaymentError>,
    close_calls: Arc<AtomicUsize>,
    query_error: Option<PaymentError>,
    now_unix: u64,
) -> (Arc<MemoryPaymentStore>, PaymentReconciler, PaymentRuntime) {
    let store = Arc::new(MemoryPaymentStore::new());
    let scope = PaymentConfigScope::tenant(&binding().tenant_id).unwrap();
    store.upsert_binding(&scope, binding()).await.unwrap();
    store.upsert_method(&scope, method()).await.unwrap();
    store.create_attempt(attempt).await.unwrap();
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
                    tenant_product_id: None,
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
                    close_calls,
                    close_error,
                    query_error,
                }),
            }],
            vec![PaymentBindingRuntime {
                binding: binding(),
                context: forge_module_payment_api::NotificationContext {
                    tenant_product_id: None,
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
                refund_verifier: None,
            }],
        ))
        .await
        .unwrap();
    let reconciler = PaymentReconciler::with_clock(
        store.clone(),
        Arc::new(runtime.clone()),
        Arc::new(ClockAt(now_unix)),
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

#[tokio::test]
async fn expired_pending_attempt_is_closed_and_marked_expired() {
    let close_calls = Arc::new(AtomicUsize::new(0));
    let (store, reconciler, _) = fixture_with(
        Some(100),
        Some("CNY"),
        PaymentAttemptStatus::Pending,
        attempt_with_expiry(PaymentAttemptStatus::Pending, Some(100)),
        None,
        close_calls.clone(),
    )
    .await;
    let result = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap();
    assert_eq!(result.attempt.status, PaymentAttemptStatus::Expired);
    assert_eq!(close_calls.load(Ordering::SeqCst), 1);
    assert!(store.outbox_events().await.is_empty());
}

#[tokio::test]
async fn paid_provider_result_wins_over_expiry() {
    let close_calls = Arc::new(AtomicUsize::new(0));
    let (store, reconciler, _) = fixture_with(
        Some(100),
        Some("CNY"),
        PaymentAttemptStatus::Paid,
        attempt_with_expiry(PaymentAttemptStatus::Pending, Some(100)),
        None,
        close_calls.clone(),
    )
    .await;
    let result = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap();
    assert_eq!(result.attempt.status, PaymentAttemptStatus::Paid);
    assert_eq!(close_calls.load(Ordering::SeqCst), 0);
    assert_eq!(store.outbox_events().await.len(), 2);
}

#[tokio::test]
async fn close_failure_keeps_attempt_pending() {
    let close_calls = Arc::new(AtomicUsize::new(0));
    let (store, reconciler, _) = fixture_with(
        Some(100),
        Some("CNY"),
        PaymentAttemptStatus::Pending,
        attempt_with_expiry(PaymentAttemptStatus::Pending, Some(100)),
        Some(PaymentError::ProviderUnavailable("close failed".into())),
        close_calls.clone(),
    )
    .await;
    let err = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_PROVIDER_UNAVAILABLE");
    assert_eq!(close_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        store
            .get_attempt("acme", &PaymentAttemptId::new("pay-1"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Pending
    );
}

#[tokio::test]
async fn paid_query_with_amount_mismatch_is_not_closed() {
    let close_calls = Arc::new(AtomicUsize::new(0));
    let (store, reconciler, _) = fixture_with(
        Some(99),
        Some("CNY"),
        PaymentAttemptStatus::Paid,
        attempt_with_expiry(PaymentAttemptStatus::Pending, Some(100)),
        None,
        close_calls.clone(),
    )
    .await;
    let err = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_AMOUNT_MISMATCH");
    assert_eq!(close_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        store
            .get_attempt("acme", &PaymentAttemptId::new("pay-1"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Pending
    );
}

#[tokio::test]
async fn order_not_found_before_grace_keeps_unknown() {
    let mut record = attempt_with_expiry(PaymentAttemptStatus::Unknown, None);
    record.created_at_unix = 900;
    let (store, reconciler, _) = fixture_at(
        Some(100),
        Some("CNY"),
        PaymentAttemptStatus::Unknown,
        record,
        None,
        Arc::new(AtomicUsize::new(0)),
        Some(PaymentError::OrderNotFound("ORDER_NOT_EXIST".into())),
        1_000,
    )
    .await;
    let err = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_ORDER_NOT_FOUND");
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
async fn order_not_found_after_grace_expires() {
    let mut record = attempt_with_expiry(PaymentAttemptStatus::Unknown, None);
    record.created_at_unix = 100;
    let (store, reconciler, _) = fixture_at(
        Some(100),
        Some("CNY"),
        PaymentAttemptStatus::Unknown,
        record,
        None,
        Arc::new(AtomicUsize::new(0)),
        Some(PaymentError::OrderNotFound("ORDER_NOT_EXIST".into())),
        1_000,
    )
    .await;
    let result = reconciler
        .reconcile("acme", &PaymentAttemptId::new("pay-1"))
        .await
        .unwrap();
    assert_eq!(result.attempt.status, PaymentAttemptStatus::Expired);
    assert_eq!(
        result.attempt.failure_code.as_deref(),
        Some("PAYMENT_ORDER_NOT_FOUND")
    );
    assert!(store.outbox_events().await.is_empty());
}

use forge_module_payment::*;
