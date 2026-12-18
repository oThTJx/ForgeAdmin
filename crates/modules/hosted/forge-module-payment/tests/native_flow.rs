use axum::body::Body;
use axum::extract::ConnectInfo;
use forge_auth::MemberPrincipal;
use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use forge_module_payment::{
    payment_member_routes, payment_public_routes, DefaultPaymentService, MemoryPaymentRateLimiter,
    MemoryPaymentStore, PaymentBindingRecord, PaymentBindingRuntime, PaymentClock,
    PaymentConfigScope, PaymentHttpState, PaymentIdGenerator, PaymentMethodRecord,
    PaymentMethodRuntime, PaymentRateLimits, PaymentRuntime, PaymentRuntimeSnapshot,
    PaymentWebhookService,
};
use forge_module_payment_api::{
    AdapterCapabilities, PayableResolver, PayableResolverRegistry, PayableSnapshot, PaymentAction,
    PaymentAdapter, PaymentAttemptStatus, PaymentBindingId, PaymentContext, PaymentFuture,
    PaymentMethodId, PaymentNotificationVerifier, PaymentOrderRequest, PaymentOrderResult,
    PaymentPayerLink, PaymentPrincipal, PaymentScene, RawNotification, VerifiedNotification,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

struct FixedClock;
impl PaymentClock for FixedClock {
    fn now_unix(&self) -> u64 {
        100
    }
}

struct SequentialIds(AtomicU64);
impl PaymentIdGenerator for SequentialIds {
    fn next_id(&self, prefix: &str) -> String {
        format!("{prefix}_{}", self.0.fetch_add(1, Ordering::SeqCst))
    }
}

struct PayerLink;
impl PaymentPayerLink for PayerLink {}

struct OrdersResolver;
impl PayableResolver for OrdersResolver {
    fn source(&self) -> &str {
        "orders"
    }

    fn resolve<'a>(
        &'a self,
        _principal: &'a PaymentPrincipal,
        payable_id: &'a str,
    ) -> PaymentFuture<'a, PayableSnapshot> {
        Box::pin(async move {
            let mut payable = PayableSnapshot::new("orders", payable_id, 100, "CNY", true)?;
            payable.owner_id = Some("member-a".into());
            Ok(payable)
        })
    }
}

#[derive(Clone, Default)]
struct TradeNo(Arc<Mutex<Option<String>>>);

struct NativeAdapter(TradeNo);
impl PaymentAdapter for NativeAdapter {
    fn scene(&self) -> PaymentScene {
        PaymentScene::WechatNative
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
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
            *self.0 .0.lock().unwrap() = Some(request.out_trade_no.clone());
            Ok(PaymentOrderResult {
                provider_trade_no: Some("wx-trade-1".into()),
                amount_minor: request.amount_minor,
                currency: request.currency.clone(),
                action: PaymentAction::QrCodeUrl {
                    url: "weixin://native".into(),
                },
            })
        })
    }
}

impl PaymentNotificationVerifier for NativeAdapter {
    fn provider(&self) -> ProviderKey {
        ProviderKey::wechat()
    }

    fn verify_notification<'a>(
        &'a self,
        _context: &'a forge_module_payment_api::NotificationContext,
        _raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        Box::pin(async move {
            let out_trade_no = self.0 .0.lock().unwrap().clone().ok_or_else(|| {
                forge_module_payment_api::PaymentError::ProviderRejected("trade not created".into())
            })?;
            Ok(VerifiedNotification {
                provider_event_id: "evt-1".into(),
                provider_trade_no: "wx-trade-1".into(),
                out_trade_no,
                merchant_id: "mch-1".into(),
                app_id: "wx-app".into(),
                seller_id: None,
                amount_minor: 100,
                currency: "CNY".into(),
                trade_state: "SUCCESS".into(),
                succeeded: true,
            })
        })
    }
}

fn application() -> IntegrationApplication {
    IntegrationApplication {
        id: ApplicationId::new("app-1"),
        tenant_id: "default".into(),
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
        tenant_id: "default".into(),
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
        public_id: "binding-public".into(),
        tenant_id: "default".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    }
}

fn method() -> PaymentMethodRecord {
    PaymentMethodRecord {
        id: PaymentMethodId::new("pm-native"),
        tenant_id: "default".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "WeChat Native".into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    }
}

async fn fixture() -> (axum::Router, Arc<MemoryPaymentStore>) {
    let store = Arc::new(MemoryPaymentStore::new());
    store
        .upsert_binding(
            &PaymentConfigScope::tenant(&binding().tenant_id).unwrap(),
            binding(),
        )
        .await
        .unwrap();
    store
        .upsert_method(
            &PaymentConfigScope::tenant(&method().tenant_id).unwrap(),
            method(),
        )
        .await
        .unwrap();
    let trade = TradeNo::default();
    let runtime = Arc::new(PaymentRuntime::empty());
    runtime
        .replace(PaymentRuntimeSnapshot::candidate(
            1,
            "default",
            vec![PaymentMethodRuntime {
                method: method(),
                binding: binding(),
                context: PaymentContext {
                    tenant_product_id: None,
                    tenant_id: "default".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "binding-public".into(),
                    provider: ProviderKey::wechat(),
                    scene: PaymentScene::WechatNative,
                    application: application(),
                    merchant: merchant(),
                    merchant_key_version_id: "merchant-1:1".into(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                adapter: Arc::new(NativeAdapter(trade.clone())),
            }],
            vec![PaymentBindingRuntime {
                binding: binding(),
                context: forge_module_payment_api::NotificationContext {
                    tenant_product_id: None,
                    tenant_id: "default".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "binding-public".into(),
                    provider: ProviderKey::wechat(),
                    application: application(),
                    merchant: merchant(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                verifier: Arc::new(NativeAdapter(trade)),
                refund_verifier: None,
            }],
        ))
        .await
        .unwrap();
    let payer_link = Arc::new(PayerLink);
    let service = Arc::new(DefaultPaymentService::new(
        store.clone(),
        runtime.clone(),
        payer_link.clone(),
        Arc::new(PayableResolverRegistry::new(vec![Arc::new(OrdersResolver)]).unwrap()),
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(1))),
    ));
    let webhooks = Arc::new(PaymentWebhookService::new(
        store.clone(),
        runtime,
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(20))),
    ));
    let state = PaymentHttpState { service, webhooks };
    let router = payment_member_routes(state.clone())
        .router
        .merge(payment_public_routes(state).router);
    (router, store)
}

fn request(method: &str, uri: &str, body: Value) -> axum::http::Request<Body> {
    let mut request = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", "Bearer member-a")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo("127.0.0.1:3456".parse::<SocketAddr>().unwrap()));
    request.extensions_mut().insert(MemberPrincipal {
        member_id: "member-a".into(),
        tenant_id: "default".into(),
        test_only: false,
    });
    request
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn refund_webhook_without_verifier_returns_not_found() {
    let (router, _) = fixture().await;
    let response = router
        .oneshot(request(
            "POST",
            "/webhooks/payment/wechat/binding-public/refund",
            json!({"id": "refund-evt-1"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn native_payment_route_creates_qr_and_callback_settles_once() {
    let (router, store) = fixture().await;
    let created = router
        .clone()
        .oneshot(request(
            "POST",
            "/member/payments",
            json!({
                "payable": {"source": "orders", "id": "order-1"},
                "method_id": "pm-native",
                "idempotency_key": "idem-1",
                "client_type": "web"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), axum::http::StatusCode::OK);
    let created = body_json(created).await;
    assert_eq!(created["data"]["action"]["kind"], "qr_code_url");
    let attempt_id = created["data"]["attempt_id"].as_str().unwrap();

    let callback = router
        .clone()
        .oneshot(request(
            "POST",
            "/webhooks/payment/wechat/binding-public",
            json!({"id": "evt-1"}),
        ))
        .await
        .unwrap();
    assert_eq!(callback.status(), axum::http::StatusCode::OK);
    let again = router
        .clone()
        .oneshot(request(
            "POST",
            "/webhooks/payment/wechat/binding-public",
            json!({"id": "evt-1"}),
        ))
        .await
        .unwrap();
    assert_eq!(again.status(), axum::http::StatusCode::OK);
    let events = store.outbox_events().await;
    assert_eq!(events.len(), 2);
    assert!(events.iter().any(|e| e.name == "payment.settled"));
    assert!(events
        .iter()
        .any(|e| e.name == forge_jobs::TOPIC_JOB_ENQUEUE_REQUESTED));

    let payment = router
        .oneshot(request(
            "GET",
            &format!("/member/payments/{attempt_id}"),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(payment.status(), axum::http::StatusCode::OK);
    let payment = body_json(payment).await;
    assert_eq!(payment["data"]["status"], "paid");
    assert_eq!(
        store
            .get_attempt(
                "default",
                &forge_module_payment_api::PaymentAttemptId::parse(attempt_id).unwrap()
            )
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Paid
    );
}

#[tokio::test]
async fn callback_route_returns_429_when_rate_limited() {
    let store = Arc::new(MemoryPaymentStore::new());
    let binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "binding-public".into(),
        tenant_id: "default".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
    store
        .upsert_binding(
            &PaymentConfigScope::tenant(&binding.tenant_id).unwrap(),
            binding.clone(),
        )
        .await
        .unwrap();
    let runtime = Arc::new(PaymentRuntime::empty());
    runtime
        .replace(PaymentRuntimeSnapshot::candidate(
            1,
            "default",
            vec![],
            vec![PaymentBindingRuntime {
                binding,
                context: forge_module_payment_api::NotificationContext {
                    tenant_product_id: None,
                    tenant_id: "default".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "binding-public".into(),
                    provider: ProviderKey::wechat(),
                    application: application(),
                    merchant: merchant(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                verifier: Arc::new(NativeAdapter(TradeNo::default())),
                refund_verifier: None,
            }],
        ))
        .await
        .unwrap();
    let payer_link = Arc::new(PayerLink);
    let service = Arc::new(DefaultPaymentService::new(
        store.clone(),
        runtime.clone(),
        payer_link.clone(),
        Arc::new(PayableResolverRegistry::new(vec![Arc::new(OrdersResolver)]).unwrap()),
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(1))),
    ));
    let webhooks = Arc::new(
        PaymentWebhookService::new(
            store,
            runtime,
            Arc::new(FixedClock),
            Arc::new(SequentialIds(AtomicU64::new(20))),
        )
        .with_rate_limiter(Arc::new(MemoryPaymentRateLimiter::new(Arc::new(
            FixedClock,
        ))))
        .with_rate_limits(PaymentRateLimits {
            create_per_minute: 10,
            refund_per_minute: 5,
            webhook_per_minute: 1,
        }),
    );
    let state = PaymentHttpState { service, webhooks };
    let router = payment_member_routes(state.clone())
        .router
        .merge(payment_public_routes(state).router);
    let first = router
        .clone()
        .oneshot(request(
            "POST",
            "/webhooks/payment/wechat/binding-public",
            json!({"id": "evt-1"}),
        ))
        .await
        .unwrap();
    assert_ne!(first.status(), axum::http::StatusCode::TOO_MANY_REQUESTS);
    let second = router
        .oneshot(request(
            "POST",
            "/webhooks/payment/wechat/binding-public",
            json!({"id": "evt-2"}),
        ))
        .await
        .unwrap();
    assert_eq!(second.status(), axum::http::StatusCode::TOO_MANY_REQUESTS);
}

use forge_module_payment::*;
