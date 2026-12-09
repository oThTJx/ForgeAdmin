use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationSnapshot,
    MerchantCredential, MerchantCredentialId, ProviderKey,
};
use forge_module_payment::{
    DefaultPaymentService, MemoryPaymentStore, PaymentBindingRecord, PaymentBindingRuntime,
    PaymentClock, PaymentIdGenerator, PaymentMethodRecord, PaymentMethodRuntime, PaymentRuntime,
    PaymentRuntimeSnapshot, PaymentStore,
};
use forge_module_payment_api::{
    CreatePaymentInput, PayableRef, PayableResolver, PayableResolverRegistry, PayableSnapshot,
    PayerCredential, PaymentAction, PaymentAdapter, PaymentAttemptStatus, PaymentBindingId,
    PaymentContext, PaymentError, PaymentFuture, PaymentMethodId, PaymentNotificationVerifier,
    PaymentOrderRequest, PaymentOrderResult, PaymentPayerAuth, PaymentPrincipal, PaymentQuery,
    PaymentQueryResult, PaymentScene, PaymentService, RawNotification, VerifiedNotification,
};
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
}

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
            let mut snapshot =
                PayableSnapshot::new("orders", payable_id, self.amount_minor, "CNY", true)?;
            snapshot.owner_id = Some("member-a".into());
            Ok(snapshot)
        })
    }
}

#[derive(Clone, Copy)]
enum AdapterMode {
    Success,
    Timeout,
}

struct FakeAdapter {
    mode: AdapterMode,
    scene: PaymentScene,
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
            close_order: false,
            create_refund: false,
            query_refund: false,
        }
    }

    fn create_order<'a>(
        &'a self,
        _context: &'a PaymentContext,
        request: &'a PaymentOrderRequest,
    ) -> PaymentFuture<'a, PaymentOrderResult> {
        Box::pin(async move {
            match self.mode {
                AdapterMode::Success => Ok(PaymentOrderResult {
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
}

struct NoopVerifier;

struct NoopPayerAuth;

impl PaymentPayerAuth for NoopPayerAuth {
    fn require_payer<'a>(
        &'a self,
        _credential: PayerCredential<'a>,
    ) -> PaymentFuture<'a, PaymentPrincipal> {
        Box::pin(async { Err(PaymentError::Unauthorized("noop".into())) })
    }
}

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

async fn fixture_service(mode: AdapterMode, amount_minor: i64) -> DefaultPaymentService {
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
    store.upsert_binding(binding.clone()).await.unwrap();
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
        store.upsert_method(method.clone()).await.unwrap();
        methods.push(PaymentMethodRuntime {
            method,
            binding: binding.clone(),
            context: PaymentContext {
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
            adapter: Arc::new(FakeAdapter { mode, scene }),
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
            }],
        ))
        .await
        .unwrap();
    DefaultPaymentService::new(
        store,
        runtime,
        Arc::new(NoopPayerAuth),
        Arc::new(
            PayableResolverRegistry::new(vec![Arc::new(OrdersResolver { amount_minor })]).unwrap(),
        ),
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(1))),
    )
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
