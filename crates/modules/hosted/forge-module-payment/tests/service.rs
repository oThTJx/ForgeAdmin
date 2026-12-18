use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationSnapshot,
    MerchantCredential, MerchantCredentialId, ProviderKey,
};
use forge_module_payment::{
    DefaultPaymentService, MemoryPaymentRateLimiter, MemoryPaymentStore, PaymentAttemptRecord,
    PaymentBindingRecord, PaymentBindingRuntime, PaymentClock, PaymentConfigScope,
    PaymentIdGenerator, PaymentMethodRecord, PaymentMethodRuntime, PaymentRateLimiter,
    PaymentRuntime, PaymentRuntimeSnapshot, UuidPaymentIdGenerator,
};
use forge_module_payment_api::{
    CreatePaymentInput, CreateRefundInput, PayableRef, PayableResolver, PayableResolverRegistry,
    PayableSnapshot, PaymentAction, PaymentAdapter, PaymentAttemptStatus, PaymentBindingId,
    PaymentContext, PaymentError, PaymentFuture, PaymentMethodId, PaymentNotificationVerifier,
    PaymentOperatorService, PaymentOrderRequest, PaymentOrderResult, PaymentPayerLink,
    PaymentPrincipal, PaymentQuery, PaymentQueryResult, PaymentRefundStatus, PaymentScene,
    PaymentService, RawNotification, RefundQuery, RefundRequest, RefundResult,
    VerifiedNotification,
};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

struct FixedClock;

impl PaymentClock for FixedClock {
    fn now_unix(&self) -> u64 {
        100
    }
}

struct SequentialIds(AtomicU64);

impl PaymentIdGenerator for SequentialIds {
    fn next_id(&self, prefix: &str) -> String {
        let value = self.0.fetch_add(1, Ordering::SeqCst);
        format!("{prefix}_{value}")
    }
}

struct OrdersResolver {
    amount_minor: i64,
    payable: bool,
}

impl PayableResolver for OrdersResolver {
    fn source(&self) -> &str {
        "orders"
    }

    fn resolve<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        payable_id: &'a str,
    ) -> PaymentFuture<'a, PayableSnapshot> {
        Box::pin(async move {
            if principal.payer_id != "member-a" {
                return Err(PaymentError::NotFound);
            }
            let mut snapshot =
                PayableSnapshot::new("orders", payable_id, self.amount_minor, "CNY", self.payable)?;
            snapshot.owner_id = Some("member-a".into());
            Ok(snapshot)
        })
    }
}

#[derive(Clone, Copy)]
enum AdapterMode {
    Success,
    Timeout,
    RefundUnavailable,
}

struct FakeAdapter {
    mode: AdapterMode,
    scene: PaymentScene,
    create_calls: Arc<AtomicU64>,
}

impl FakeAdapter {
    fn new(mode: AdapterMode, scene: PaymentScene) -> Self {
        Self {
            mode,
            scene,
            create_calls: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl PaymentAdapter for FakeAdapter {
    fn scene(&self) -> PaymentScene {
        self.scene
    }

    fn capabilities(&self) -> forge_module_payment_api::AdapterCapabilities {
        forge_module_payment_api::AdapterCapabilities {
            create_order: true,
            query_order: true,
            verify_notification: true,
            close_order: true,
            create_refund: true,
            query_refund: true,
        }
    }

    fn create_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        request: &'a PaymentOrderRequest,
    ) -> PaymentFuture<'a, PaymentOrderResult> {
        Box::pin(async move {
            self.create_calls.fetch_add(1, Ordering::SeqCst);
            match self.mode {
                AdapterMode::Success | AdapterMode::RefundUnavailable => Ok(PaymentOrderResult {
                    provider_trade_no: Some("wx-trade-1".into()),
                    amount_minor: request.amount_minor,
                    currency: request.currency.clone(),
                    action: PaymentAction::QrCodeUrl {
                        url: "weixin://native".into(),
                    },
                }),
                AdapterMode::Timeout => {
                    Err(PaymentError::TimeoutUnknown("provider timeout".into()))
                }
            }
        })
    }

    fn query_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a PaymentQuery,
    ) -> PaymentFuture<'a, PaymentQueryResult> {
        Box::pin(async {
            Ok(PaymentQueryResult {
                provider_trade_no: Some("wx-trade-1".into()),
                amount_minor: Some(100),
                currency: Some("CNY".into()),
                status: PaymentAttemptStatus::Paid,
                trade_state: "SUCCESS".into(),
            })
        })
    }

    fn close_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        _request: &'a forge_module_payment_api::PaymentClose,
    ) -> PaymentFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn create_refund<'a>(
        &'a self,
        _context: &'a PaymentContext,
        request: &'a RefundRequest,
    ) -> PaymentFuture<'a, RefundResult> {
        Box::pin(async move {
            if matches!(self.mode, AdapterMode::RefundUnavailable) {
                return Err(PaymentError::ProviderUnavailable(
                    "refund transport unavailable".into(),
                ));
            }
            Ok(RefundResult {
                provider_refund_id: Some("wx-refund-1".into()),
                status: PaymentRefundStatus::Pending,
                amount_minor: request.amount_minor,
                currency: request.currency.clone(),
            })
        })
    }

    fn query_refund<'a>(
        &'a self,
        _context: &'a PaymentContext,
        request: &'a RefundQuery,
    ) -> PaymentFuture<'a, RefundResult> {
        Box::pin(async move {
            Ok(RefundResult {
                provider_refund_id: Some(request.out_refund_no.clone()),
                status: PaymentRefundStatus::Succeeded,
                amount_minor: 100,
                currency: "CNY".into(),
            })
        })
    }
}

struct NoopVerifier;

struct NoopPayerLink;

impl PaymentPayerLink for NoopPayerLink {}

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

fn integration_fixture() -> IntegrationSnapshot {
    IntegrationSnapshot {
        generation: 1,
        applications: vec![IntegrationApplication {
            id: ApplicationId::new("app-1"),
            tenant_id: "acme".into(),
            connection_id: "conn-app".into(),
            provider: ProviderKey::wechat(),
            app_type: IntegrationApplicationType::WechatMiniProgram,
            app_id: "wx_mnp".into(),
            display_name: "Mini Program".into(),
            enabled: true,
            config_version: 1,
        }],
        merchants: vec![MerchantCredential {
            id: MerchantCredentialId::new("merchant-1"),
            tenant_id: "acme".into(),
            connection_id: "conn-merchant".into(),
            provider: ProviderKey::wechat(),
            merchant_id: "mch-1".into(),
            display_name: "Merchant".into(),
            enabled: true,
            config_version: 1,
        }],
        trust_keys: Vec::new(),
    }
}

async fn fixture_service_parts(
    mode: AdapterMode,
    amount_minor: i64,
) -> (DefaultPaymentService, Arc<MemoryPaymentStore>) {
    fixture_service_parts_with_options(mode, amount_minor, true).await
}

async fn fixture_service_parts_with_options(
    mode: AdapterMode,
    amount_minor: i64,
    payable: bool,
) -> (DefaultPaymentService, Arc<MemoryPaymentStore>) {
    let store = Arc::new(MemoryPaymentStore::new());
    let integration_snapshot = integration_fixture();
    let binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "binding-public-1".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
    let scope = PaymentConfigScope::tenant(&binding.tenant_id).unwrap();
    store.upsert_binding(&scope, binding.clone()).await.unwrap();
    let mut methods = Vec::new();
    for method_id in ["pm_wechat_native", "pm_other"] {
        let scene = if method_id == "pm_other" {
            PaymentScene::WechatH5
        } else {
            PaymentScene::WechatNative
        };
        let method = PaymentMethodRecord {
            id: PaymentMethodId::new(method_id),
            tenant_id: "acme".into(),
            binding_id: PaymentBindingId::new("binding-1"),
            provider: ProviderKey::wechat(),
            scene,
            display_name: method_id.into(),
            allowed_return_urls: Vec::new(),
            enabled: true,
            config_version: 1,
        };
        store.upsert_method(&scope, method.clone()).await.unwrap();
        methods.push(PaymentMethodRuntime {
            method,
            binding: binding.clone(),
            context: PaymentContext {
                tenant_product_id: None,
                tenant_id: "acme".into(),
                binding_id: "binding-1".into(),
                binding_public_id: "binding-public-1".into(),
                provider: ProviderKey::wechat(),
                scene,
                application: integration_snapshot.applications[0].clone(),
                merchant: integration_snapshot.merchants[0].clone(),
                merchant_key_version_id: "merchant-1:1".into(),
                config_version: 1,
                trust_keys: Vec::new(),
            },
            adapter: Arc::new(FakeAdapter::new(mode, scene)),
        });
    }
    let runtime = Arc::new(PaymentRuntime::empty());
    runtime
        .replace(PaymentRuntimeSnapshot::candidate(
            1,
            "acme",
            methods,
            vec![PaymentBindingRuntime {
                binding,
                context: forge_module_payment_api::NotificationContext {
                    tenant_product_id: None,
                    tenant_id: "acme".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "binding-public-1".into(),
                    provider: ProviderKey::wechat(),
                    application: integration_snapshot.applications[0].clone(),
                    merchant: integration_snapshot.merchants[0].clone(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                verifier: Arc::new(NoopVerifier),
                refund_verifier: None,
            }],
        ))
        .await
        .unwrap();
    let service = DefaultPaymentService::new(
        store.clone(),
        runtime,
        Arc::new(NoopPayerLink),
        Arc::new(
            PayableResolverRegistry::new(vec![Arc::new(OrdersResolver {
                amount_minor,
                payable,
            })])
            .unwrap(),
        ),
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(1))),
    );
    (service, store)
}

struct FailingLimiter;

impl PaymentRateLimiter for FailingLimiter {
    fn hit<'a>(&'a self, _key: &'a str, _limit: u32, _window_secs: u64) -> PaymentFuture<'a, bool> {
        Box::pin(async {
            Err(PaymentError::Unavailable(
                "rate limiter store unavailable".into(),
            ))
        })
    }

    fn prune_before<'a>(&'a self, _cutoff_unix: u64, _limit: u64) -> PaymentFuture<'a, u64> {
        Box::pin(async { Ok(0) })
    }
}

async fn fixture_service(mode: AdapterMode, amount_minor: i64) -> DefaultPaymentService {
    fixture_service_parts(mode, amount_minor).await.0
}

fn fixture_principal() -> PaymentPrincipal {
    PaymentPrincipal {
        tenant_id: "acme".into(),
        payer_id: "member-a".into(),
    }
}

fn fixture_input(method_id: &str) -> CreatePaymentInput {
    CreatePaymentInput {
        payable: PayableRef {
            source: "orders".into(),
            payable_id: "order-1".into(),
        },
        method_id: PaymentMethodId::new(method_id),
        idempotency_key: "idem-1".into(),
        client_context: forge_module_payment_api::ClientContext {
            client_type: forge_module_payment_api::ClientType::Web,
            client_ip: None,
            return_url: None,
        },
    }
}

#[tokio::test]
async fn service_uses_payable_amount() {
    let service = fixture_service(AdapterMode::Success, 100).await;
    let result = service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    assert_eq!(result.amount_minor, 100);
    assert_eq!(result.status, PaymentAttemptStatus::Pending);
}

#[tokio::test]
async fn created_attempt_has_expiry() {
    let (service, store) = fixture_service_parts(AdapterMode::Success, 100).await;
    let result = service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    let attempt = store
        .get_attempt("acme", &result.attempt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.expires_at_unix, Some(100 + 1_800));
}

#[tokio::test]
async fn timeout_after_submit_becomes_unknown() {
    let service = fixture_service(AdapterMode::Timeout, 100).await;
    let result = service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    assert_eq!(result.status, PaymentAttemptStatus::Unknown);
    assert!(result.action.is_none());
}

#[tokio::test]
async fn timeout_enqueues_idempotent_reconciliation_job() {
    let (service, store) = fixture_service_parts(AdapterMode::Timeout, 100).await;
    service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    let events = store.outbox_events().await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].name, forge_jobs::TOPIC_JOB_ENQUEUE_REQUESTED);
    let request = forge_jobs::parse_enqueue_request(&events[0]).unwrap();
    assert_eq!(request.name, forge_module_payment::JOB_PAYMENT_RECONCILE);
    assert!(request.unique_key.starts_with("payment:reconcile:"));
}

#[tokio::test]
async fn idempotent_replay_returns_existing_attempt_after_payable_closes() {
    let (service, store) =
        fixture_service_parts_with_options(AdapterMode::Success, 100, false).await;
    let input = fixture_input("pm_wechat_native");
    let request_sha256 = hex::encode(Sha256::digest(
        serde_json::to_vec(&serde_json::json!({
            "source": input.payable.source,
            "payable_id": input.payable.payable_id,
            "method_id": input.method_id.as_str(),
            "client_type": input.client_context.client_type,
            "return_url": input.client_context.return_url,
        }))
        .unwrap(),
    ));
    store
        .create_attempt(PaymentAttemptRecord {
            id: forge_module_payment_api::PaymentAttemptId::new("pay_existing"),
            tenant_id: "acme".into(),
            method_id: PaymentMethodId::new("pm_wechat_native"),
            provider: ProviderKey::wechat(),
            scene: PaymentScene::WechatNative,
            binding_id: PaymentBindingId::new("binding-1"),
            application_id: "app-1".into(),
            merchant_credential_id: "merchant-1".into(),
            merchant_key_version_id: "merchant-1:1".into(),
            config_version: 1,
            source: "orders".into(),
            payable_id: "order-1".into(),
            out_trade_no: "trade-existing".into(),
            amount_minor: 100,
            currency: "CNY".into(),
            status: PaymentAttemptStatus::Pending,
            idempotency_key: "idem-1".into(),
            request_sha256,
            provider_trade_no: Some("wx-existing".into()),
            client_action_json: Some(serde_json::json!({
                "kind": "qr_code_url",
                "url": "weixin://existing"
            })),
            failure_code: None,
            failure_message: None,
            expires_at_unix: None,
            paid_at_unix: None,
            created_at_unix: 1,
            updated_at_unix: 1,
        })
        .await
        .unwrap();

    let replayed = service
        .create_payment(&fixture_principal(), input)
        .await
        .unwrap();

    assert_eq!(replayed.attempt_id.as_str(), "pay_existing");
}

#[tokio::test]
async fn create_payment_rejects_return_url_outside_method_allowlist() {
    let service = fixture_service(AdapterMode::Success, 100).await;
    let mut input = fixture_input("pm_wechat_native");
    input.client_context.return_url = Some("https://evil.example/return".into());

    let err = service
        .create_payment(&fixture_principal(), input)
        .await
        .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_INVALID_REQUEST");
}

#[tokio::test]
async fn reused_key_with_different_request_is_a_conflict() {
    let service = fixture_service(AdapterMode::Success, 100).await;
    service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    let err = service
        .create_payment(&fixture_principal(), fixture_input("pm_other"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_CONFLICT");
}

#[tokio::test]
async fn close_marks_pending_attempt_closed() {
    let service = fixture_service(AdapterMode::Success, 100).await;
    let payment = service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    let closed = service
        .close_payment(&fixture_principal(), &payment.attempt_id)
        .await
        .unwrap();
    assert_eq!(closed.status, PaymentAttemptStatus::Closed);
}

async fn paid_attempt() -> (
    DefaultPaymentService,
    Arc<MemoryPaymentStore>,
    forge_module_payment_api::PaymentAttemptId,
) {
    paid_attempt_with_mode(AdapterMode::Success).await
}

async fn paid_attempt_with_mode(
    mode: AdapterMode,
) -> (
    DefaultPaymentService,
    Arc<MemoryPaymentStore>,
    forge_module_payment_api::PaymentAttemptId,
) {
    let (service, store) = fixture_service_parts(mode, 100).await;
    let payment = service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    store
        .transition_attempt(
            "acme",
            &payment.attempt_id,
            PaymentAttemptStatus::Pending,
            PaymentAttemptStatus::Paid,
            2,
        )
        .await
        .unwrap();
    (service, store, payment.attempt_id)
}

#[tokio::test]
async fn duplicate_refund_request_returns_existing_refund() {
    let (service, _, attempt_id) = paid_attempt().await;
    let input = CreateRefundInput {
        attempt_id,
        amount_minor: 60,
        idempotency_key: "refund-idem-1".into(),
        reason: Some("requested".into()),
    };
    let first = service
        .refund(&fixture_principal(), input.clone())
        .await
        .unwrap();
    let second = service.refund(&fixture_principal(), input).await.unwrap();
    assert_eq!(first.id, second.id);
}

#[tokio::test]
async fn refund_above_remaining_amount_is_rejected() {
    let (service, _, attempt_id) = paid_attempt().await;
    service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id: attempt_id.clone(),
                amount_minor: 60,
                idempotency_key: "refund-idem-1".into(),
                reason: None,
            },
        )
        .await
        .unwrap();
    let err = service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id,
                amount_minor: 50,
                idempotency_key: "refund-idem-2".into(),
                reason: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_AMOUNT_MISMATCH");
}

#[tokio::test]
async fn abnormal_refund_keeps_reservation_until_resolved() {
    let (service, store, attempt_id) = paid_attempt().await;
    let first = service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id: attempt_id.clone(),
                amount_minor: 100,
                idempotency_key: "refund-abnormal-1".into(),
                reason: None,
            },
        )
        .await
        .unwrap();

    let mut failed = store.get_refund("acme", &first.id).await.unwrap().unwrap();
    failed.status = PaymentRefundStatus::Failed;
    failed.failure_code = Some("PAYMENT_REFUND_ABNORMAL".into());
    failed.failure_message = Some("provider reported ABNORMAL refund".into());
    failed.updated_at_unix = 101;
    store
        .apply_refund_result(failed.clone(), PaymentRefundStatus::Pending, None)
        .await
        .unwrap();

    let err = service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id: attempt_id.clone(),
                amount_minor: 100,
                idempotency_key: "refund-abnormal-2".into(),
                reason: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_AMOUNT_MISMATCH");

    let mut succeeded = failed;
    succeeded.status = PaymentRefundStatus::Succeeded;
    succeeded.failure_code = None;
    succeeded.failure_message = None;
    succeeded.updated_at_unix = 102;
    store
        .apply_refund_result(succeeded, PaymentRefundStatus::Failed, None)
        .await
        .unwrap();
    let attempt = store
        .get_attempt("acme", &attempt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, PaymentAttemptStatus::Refunded);
}

#[tokio::test]
async fn closed_abnormal_refund_releases_reservation() {
    let (service, store, attempt_id) = paid_attempt().await;
    let first = service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id: attempt_id.clone(),
                amount_minor: 100,
                idempotency_key: "refund-closed-1".into(),
                reason: None,
            },
        )
        .await
        .unwrap();
    let mut failed = store.get_refund("acme", &first.id).await.unwrap().unwrap();
    failed.status = PaymentRefundStatus::Failed;
    failed.failure_code = Some("PAYMENT_REFUND_ABNORMAL".into());
    failed.updated_at_unix = 101;
    store
        .apply_refund_result(failed.clone(), PaymentRefundStatus::Pending, None)
        .await
        .unwrap();

    failed.status = PaymentRefundStatus::Closed;
    failed.failure_code = None;
    failed.updated_at_unix = 102;
    store
        .apply_refund_result(failed, PaymentRefundStatus::Failed, None)
        .await
        .unwrap();

    let second = service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id,
                amount_minor: 100,
                idempotency_key: "refund-closed-2".into(),
                reason: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(second.amount_minor, 100);
}

#[tokio::test]
async fn refund_reserves_amount_before_provider_dispatch() {
    let (service, store, attempt_id) = paid_attempt().await;
    service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id: attempt_id.clone(),
                amount_minor: 60,
                idempotency_key: "refund-idem-1".into(),
                reason: None,
            },
        )
        .await
        .unwrap();

    let attempt = store
        .get_attempt("acme", &attempt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt.status, PaymentAttemptStatus::Refunding);
}

#[tokio::test]
async fn concurrent_refunds_cannot_exceed_original_amount() {
    let (service, _, attempt_id) = paid_attempt().await;
    let first_service = service.clone();
    let second_service = service.clone();
    let first_attempt_id = attempt_id.clone();
    let second_attempt_id = attempt_id;
    let first = tokio::spawn(async move {
        first_service
            .refund(
                &fixture_principal(),
                CreateRefundInput {
                    attempt_id: first_attempt_id,
                    amount_minor: 80,
                    idempotency_key: "refund-idem-a".into(),
                    reason: None,
                },
            )
            .await
    });
    let second = tokio::spawn(async move {
        second_service
            .refund(
                &fixture_principal(),
                CreateRefundInput {
                    attempt_id: second_attempt_id,
                    amount_minor: 80,
                    idempotency_key: "refund-idem-b".into(),
                    reason: None,
                },
            )
            .await
    });
    let outcomes = [first.await.unwrap(), second.await.unwrap()];
    assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(outcomes
        .iter()
        .filter_map(|result| result.as_ref().err())
        .any(|error| error.code() == "PAYMENT_AMOUNT_MISMATCH"));
}

#[tokio::test]
async fn another_payer_cannot_query_a_terminal_refund() {
    let (service, _, attempt_id) = paid_attempt().await;
    let refund = service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id,
                amount_minor: 100,
                idempotency_key: "refund-idem-owner".into(),
                reason: None,
            },
        )
        .await
        .unwrap();
    let other = PaymentPrincipal {
        tenant_id: "acme".into(),
        payer_id: "member-b".into(),
    };
    let err = service.query_refund(&other, &refund.id).await.unwrap_err();
    assert_eq!(err.code(), "PAYMENT_NOT_FOUND");
}

#[tokio::test]
async fn refund_provider_unavailable_records_specific_diagnostic_code() {
    let (service, store, attempt_id) = paid_attempt_with_mode(AdapterMode::RefundUnavailable).await;
    let refund = service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id,
                amount_minor: 50,
                idempotency_key: "refund-provider-unavailable".into(),
                reason: None,
            },
        )
        .await
        .unwrap();

    let record = store.get_refund("acme", &refund.id).await.unwrap().unwrap();
    assert_eq!(record.status, PaymentRefundStatus::Unknown);
    assert_eq!(
        record.failure_code.as_deref(),
        Some("PAYMENT_PROVIDER_UNAVAILABLE")
    );
}

#[test]
fn generated_trade_number_fits_wechat_contract() {
    let ids = UuidPaymentIdGenerator;
    for _ in 0..100 {
        let trade_no = ids.next_id("trade");
        assert!(
            (6..=32).contains(&trade_no.len()),
            "trade number must satisfy WeChat's 6-32 character limit: {trade_no}"
        );
        assert!(trade_no
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'|' | b'*')));
        assert!(trade_no.starts_with("trade_"));
    }
}

#[tokio::test]
async fn a_second_idempotency_key_reuses_the_live_attempt_for_the_same_payable() {
    let service = fixture_service(AdapterMode::Success, 100).await;
    let first = service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap();
    let mut second_input = fixture_input("pm_wechat_native");
    second_input.idempotency_key = "idem-2".into();
    let second = service
        .create_payment(&fixture_principal(), second_input)
        .await
        .unwrap();

    assert_eq!(first.attempt_id, second.attempt_id);
}

#[tokio::test]
async fn a_paid_payable_cannot_be_charged_again() {
    let (service, store, attempt_id) = paid_attempt().await;
    let mut input = fixture_input("pm_wechat_native");
    input.idempotency_key = "idem-after-paid".into();
    let err = service
        .create_payment(&fixture_principal(), input)
        .await
        .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_CONFLICT");
    assert_eq!(
        store
            .get_attempt("acme", &attempt_id)
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Paid
    );
}

async fn attempt_for_amount(
    store: &MemoryPaymentStore,
    status: PaymentAttemptStatus,
) -> forge_module_payment_api::PaymentAttemptId {
    let attempt_id = forge_module_payment_api::PaymentAttemptId::new("pay_stale_amount");
    store
        .create_attempt(PaymentAttemptRecord {
            id: attempt_id.clone(),
            tenant_id: "acme".into(),
            method_id: PaymentMethodId::new("pm_wechat_native"),
            provider: ProviderKey::wechat(),
            scene: PaymentScene::WechatNative,
            binding_id: PaymentBindingId::new("binding-1"),
            application_id: "app-1".into(),
            merchant_credential_id: "merchant-1".into(),
            merchant_key_version_id: "merchant-1:1".into(),
            config_version: 1,
            source: "orders".into(),
            payable_id: "order-1".into(),
            out_trade_no: "trade-stale".into(),
            amount_minor: 100,
            currency: "CNY".into(),
            status,
            idempotency_key: "idem-stale".into(),
            request_sha256: "hash-stale".into(),
            provider_trade_no: Some("wx-stale".into()),
            client_action_json: None,
            failure_code: None,
            failure_message: None,
            expires_at_unix: None,
            paid_at_unix: None,
            created_at_unix: 1,
            updated_at_unix: 1,
        })
        .await
        .unwrap();
    attempt_id
}

#[tokio::test]
async fn query_remains_readable_after_the_payable_amount_changes() {
    let (service, store) =
        fixture_service_parts_with_options(AdapterMode::Success, 250, true).await;
    let attempt_id = attempt_for_amount(&store, PaymentAttemptStatus::Pending).await;

    let view = service
        .query_payment(&fixture_principal(), &attempt_id)
        .await
        .unwrap();

    assert_eq!(view.amount_minor, 100);
}

#[tokio::test]
async fn refund_uses_the_attempt_snapshot_after_the_payable_amount_changes() {
    let (service, store) =
        fixture_service_parts_with_options(AdapterMode::Success, 250, true).await;
    let attempt_id = attempt_for_amount(&store, PaymentAttemptStatus::Paid).await;

    let refund = service
        .refund(
            &fixture_principal(),
            CreateRefundInput {
                attempt_id,
                amount_minor: 40,
                idempotency_key: "refund-after-amount-change".into(),
                reason: None,
            },
        )
        .await
        .unwrap();

    assert_eq!(refund.amount_minor, 40);
}

#[tokio::test]
async fn closing_an_already_paid_attempt_returns_its_terminal_state() {
    let (service, _, attempt_id) = paid_attempt().await;
    let view = service
        .close_payment(&fixture_principal(), &attempt_id)
        .await
        .unwrap();
    assert_eq!(view.status, PaymentAttemptStatus::Paid);
}

#[tokio::test]
async fn operator_refund_does_not_require_payer_ownership() {
    let (service, _, attempt_id) = paid_attempt().await;
    let foreign = PaymentPrincipal {
        tenant_id: "acme".into(),
        payer_id: "member-b".into(),
    };
    let err = service
        .refund(
            &foreign,
            CreateRefundInput {
                attempt_id: attempt_id.clone(),
                amount_minor: 40,
                idempotency_key: "op-owner-c".into(),
                reason: None,
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, PaymentError::NotFound));

    let refund = service
        .refund_as_operator(
            "acme",
            CreateRefundInput {
                attempt_id,
                amount_minor: 40,
                idempotency_key: "op-owner".into(),
                reason: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(refund.refund.amount_minor, 40);
    assert!(!refund.replayed);
}

#[tokio::test]
async fn operator_refund_is_tenant_scoped() {
    let (service, _, attempt_id) = paid_attempt().await;
    let err = service
        .refund_as_operator(
            "globex",
            CreateRefundInput {
                attempt_id,
                amount_minor: 40,
                idempotency_key: "op-tenant".into(),
                reason: None,
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, PaymentError::NotFound));
}

#[tokio::test]
async fn operator_refund_is_idempotent() {
    let (service, _, attempt_id) = paid_attempt().await;
    let input = CreateRefundInput {
        attempt_id,
        amount_minor: 40,
        idempotency_key: "op-idem".into(),
        reason: Some("ops".into()),
    };
    let first = service
        .refund_as_operator("acme", input.clone())
        .await
        .unwrap();
    let second = service.refund_as_operator("acme", input).await.unwrap();
    assert_eq!(first.refund.id, second.refund.id);
    assert!(!first.replayed);
    assert!(second.replayed);
}

#[tokio::test]
async fn create_is_rate_limited_per_payer() {
    let (service, _) = fixture_service_parts(AdapterMode::Success, 100).await;
    let service = service.with_rate_limiter(Arc::new(MemoryPaymentRateLimiter::new(Arc::new(
        FixedClock,
    ))));
    for i in 0..10 {
        let mut input = fixture_input("pm_wechat_native");
        input.payable.payable_id = format!("order-{i}");
        input.idempotency_key = format!("idem-{i}");
        service
            .create_payment(&fixture_principal(), input)
            .await
            .unwrap();
    }
    let mut input = fixture_input("pm_wechat_native");
    input.payable.payable_id = "order-11".into();
    input.idempotency_key = "idem-11".into();
    let err = service
        .create_payment(&fixture_principal(), input)
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_RATE_LIMITED");
}

#[tokio::test]
async fn limiter_store_failure_fails_closed() {
    let adapter = FakeAdapter::new(AdapterMode::Success, PaymentScene::WechatNative);
    let create_calls = adapter.create_calls.clone();
    let store = Arc::new(MemoryPaymentStore::new());
    let integration_snapshot = integration_fixture();
    let binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "binding-public-1".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
    let scope = PaymentConfigScope::tenant(&binding.tenant_id).unwrap();
    store.upsert_binding(&scope, binding.clone()).await.unwrap();
    let method = PaymentMethodRecord {
        id: PaymentMethodId::new("pm_wechat_native"),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "native".into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    };
    store.upsert_method(&scope, method.clone()).await.unwrap();
    let runtime = Arc::new(PaymentRuntime::empty());
    runtime
        .replace(PaymentRuntimeSnapshot::candidate(
            1,
            "acme",
            vec![PaymentMethodRuntime {
                method,
                binding: binding.clone(),
                context: PaymentContext {
                    tenant_product_id: None,
                    tenant_id: "acme".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "binding-public-1".into(),
                    provider: ProviderKey::wechat(),
                    scene: PaymentScene::WechatNative,
                    application: integration_snapshot.applications[0].clone(),
                    merchant: integration_snapshot.merchants[0].clone(),
                    merchant_key_version_id: "merchant-1:1".into(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                adapter: Arc::new(adapter),
            }],
            vec![PaymentBindingRuntime {
                binding,
                context: forge_module_payment_api::NotificationContext {
                    tenant_product_id: None,
                    tenant_id: "acme".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "binding-public-1".into(),
                    provider: ProviderKey::wechat(),
                    application: integration_snapshot.applications[0].clone(),
                    merchant: integration_snapshot.merchants[0].clone(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                verifier: Arc::new(NoopVerifier),
                refund_verifier: None,
            }],
        ))
        .await
        .unwrap();
    let service = DefaultPaymentService::new(
        store,
        runtime,
        Arc::new(NoopPayerLink),
        Arc::new(
            PayableResolverRegistry::new(vec![Arc::new(OrdersResolver {
                amount_minor: 100,
                payable: true,
            })])
            .unwrap(),
        ),
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(1))),
    )
    .with_rate_limiter(Arc::new(FailingLimiter));
    let err = service
        .create_payment(&fixture_principal(), fixture_input("pm_wechat_native"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_UNAVAILABLE");
    assert_eq!(create_calls.load(Ordering::SeqCst), 0);
}

use forge_module_payment::*;
