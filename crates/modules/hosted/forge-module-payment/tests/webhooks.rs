use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationSnapshot,
    MerchantCredential, MerchantCredentialId, ProviderKey,
};
use forge_module_payment::{
    MemoryPaymentRateLimiter, MemoryPaymentStore, PaymentAttemptRecord, PaymentBindingRecord,
    PaymentBindingRuntime, PaymentClock, PaymentConfigScope, PaymentIdGenerator,
    PaymentMethodRecord, PaymentMethodRuntime, PaymentRateLimits, PaymentRefundRecord,
    PaymentRuntime, PaymentRuntimeSnapshot, PaymentWebhookService,
};
use forge_module_payment_api::{
    AdapterCapabilities, NotificationContext, PaymentAdapter, PaymentAttemptId,
    PaymentAttemptStatus, PaymentBindingId, PaymentContext, PaymentFuture, PaymentMethodId,
    PaymentNotificationVerifier, PaymentRefundId, PaymentRefundNotificationVerifier,
    PaymentRefundStatus, PaymentScene, RawNotification, VerifiedNotification,
    VerifiedRefundNotification,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

struct FixedClock;
impl PaymentClock for FixedClock {
    fn now_unix(&self) -> u64 {
        100
    }
}

async fn retained_notification(
    store: &MemoryPaymentStore,
    provider_event_id: &str,
) -> forge_module_payment::PaymentNotificationRecord {
    store
        .list_notifications("acme", 0, 50)
        .await
        .unwrap()
        .0
        .into_iter()
        .find(|row| row.provider_event_id == provider_event_id)
        .expect("notification is retained")
}

struct SequentialIds(AtomicU64);
impl PaymentIdGenerator for SequentialIds {
    fn next_id(&self, prefix: &str) -> String {
        format!("{prefix}_{}", self.0.fetch_add(1, Ordering::SeqCst))
    }
}

struct NotifyAdapter {
    merchant_id: String,
}

impl PaymentAdapter for NotifyAdapter {
    fn scene(&self) -> PaymentScene {
        PaymentScene::WechatNative
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            create_order: false,
            query_order: true,
            verify_notification: true,
            close_order: false,
            create_refund: false,
            query_refund: false,
        }
    }

    fn verify_notification<'a>(
        &'a self,
        _context: &'a PaymentContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        Box::pin(async move {
            Ok(VerifiedNotification {
                provider_event_id: event_id(&raw),
                provider_trade_no: "wx-1".into(),
                out_trade_no: "trade_1".into(),
                merchant_id: self.merchant_id.clone(),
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

impl PaymentNotificationVerifier for NotifyAdapter {
    fn provider(&self) -> ProviderKey {
        ProviderKey::wechat()
    }

    fn verify_notification<'a>(
        &'a self,
        _context: &'a NotificationContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        Box::pin(async move {
            Ok(VerifiedNotification {
                provider_event_id: event_id(&raw),
                provider_trade_no: "wx-1".into(),
                out_trade_no: "trade_1".into(),
                merchant_id: self.merchant_id.clone(),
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

struct FakeRefundVerifier {
    merchant_id: String,
    amount_minor: i64,
    total_amount_minor: i64,
    refund_status: String,
    out_refund_no: String,
}

impl PaymentRefundNotificationVerifier for FakeRefundVerifier {
    fn provider(&self) -> ProviderKey {
        ProviderKey::wechat()
    }

    fn verify_refund_notification<'a>(
        &'a self,
        _context: &'a NotificationContext,
        raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedRefundNotification> {
        Box::pin(async move {
            Ok(VerifiedRefundNotification {
                provider_event_id: event_id(&raw),
                provider_refund_id: "wx-refund-1".into(),
                out_refund_no: self.out_refund_no.clone(),
                out_trade_no: "trade_1".into(),
                merchant_id: self.merchant_id.clone(),
                amount_minor: self.amount_minor,
                total_amount_minor: self.total_amount_minor,
                currency: "CNY".into(),
                refund_status: self.refund_status.clone(),
            })
        })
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
            app_id: "wx-app".into(),
            display_name: "Application".into(),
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

async fn fixture_service(merchant_id: &str) -> (Arc<MemoryPaymentStore>, PaymentWebhookService) {
    let store = Arc::new(MemoryPaymentStore::new());
    let scope = PaymentConfigScope::tenant("acme").unwrap();
    store
        .upsert_binding(
            &scope,
            PaymentBindingRecord {
                id: PaymentBindingId::new("binding-1"),
                public_id: "bind-public-1".into(),
                tenant_id: "acme".into(),
                application_id: "app-1".into(),
                merchant_credential_id: "merchant-1".into(),
                enabled: true,
            },
        )
        .await
        .unwrap();
    store
        .upsert_binding(
            &scope,
            PaymentBindingRecord {
                id: PaymentBindingId::new("binding-2"),
                public_id: "bind-public-2".into(),
                tenant_id: "acme".into(),
                application_id: "app-1".into(),
                merchant_credential_id: "merchant-1".into(),
                enabled: true,
            },
        )
        .await
        .unwrap();
    store
        .upsert_method(
            &scope,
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
            },
        )
        .await
        .unwrap();
    store
        .create_attempt(PaymentAttemptRecord {
            id: PaymentAttemptId::new("attempt-1"),
            tenant_id: "acme".into(),
            method_id: PaymentMethodId::new("pm-1"),
            provider: ProviderKey::wechat(),
            scene: PaymentScene::WechatNative,
            binding_id: PaymentBindingId::new("binding-1"),
            application_id: "app-1".into(),
            merchant_credential_id: "merchant-1".into(),
            merchant_key_version_id: "key-1".into(),
            config_version: 1,
            source: "orders".into(),
            payable_id: "order-1".into(),
            out_trade_no: "trade_1".into(),
            amount_minor: 100,
            currency: "CNY".into(),
            status: PaymentAttemptStatus::Pending,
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
        })
        .await
        .unwrap();
    let integration_snapshot = integration_fixture();
    let method = PaymentMethodRecord {
        id: PaymentMethodId::new("pm-1"),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "Native".into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    };
    let binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "bind-public-1".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
    let second_binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-2"),
        public_id: "bind-public-2".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
    let notification_context = forge_module_payment_api::NotificationContext {
        tenant_product_id: None,
        tenant_id: "acme".into(),
        binding_id: "binding-1".into(),
        binding_public_id: "bind-public-1".into(),
        provider: ProviderKey::wechat(),
        application: integration_snapshot.applications[0].clone(),
        merchant: integration_snapshot.merchants[0].clone(),
        config_version: 1,
        trust_keys: Vec::new(),
    };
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
                    binding_public_id: "bind-public-1".into(),
                    provider: ProviderKey::wechat(),
                    scene: PaymentScene::WechatNative,
                    application: integration_snapshot.applications[0].clone(),
                    merchant: integration_snapshot.merchants[0].clone(),
                    merchant_key_version_id: "merchant-1:1".into(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                adapter: Arc::new(NotifyAdapter {
                    merchant_id: merchant_id.into(),
                }),
            }],
            vec![
                PaymentBindingRuntime {
                    binding,
                    context: notification_context,
                    verifier: Arc::new(NotifyAdapter {
                        merchant_id: merchant_id.into(),
                    }),
                    refund_verifier: None,
                },
                PaymentBindingRuntime {
                    binding: second_binding,
                    context: forge_module_payment_api::NotificationContext {
                        tenant_product_id: None,
                        tenant_id: "acme".into(),
                        binding_id: "binding-2".into(),
                        binding_public_id: "bind-public-2".into(),
                        provider: ProviderKey::wechat(),
                        application: integration_snapshot.applications[0].clone(),
                        merchant: integration_snapshot.merchants[0].clone(),
                        config_version: 1,
                        trust_keys: Vec::new(),
                    },
                    verifier: Arc::new(NotifyAdapter {
                        merchant_id: merchant_id.into(),
                    }),
                    refund_verifier: None,
                },
            ],
        ))
        .await
        .unwrap();
    let service = PaymentWebhookService::new(
        store.clone(),
        runtime,
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(10))),
    );
    (store, service)
}

fn notification() -> RawNotification {
    notification_with_id("evt-1")
}

fn notification_with_id(id: &str) -> RawNotification {
    RawNotification {
        headers: Default::default(),
        query: Default::default(),
        body: serde_json::json!({ "id": id }).to_string().into_bytes(),
        received_at_unix: 100,
    }
}

fn event_id(raw: &RawNotification) -> String {
    serde_json::from_slice::<serde_json::Value>(&raw.body)
        .ok()
        .and_then(|value| {
            value
                .get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "evt-unknown".into())
}

#[tokio::test]
async fn wrong_merchant_does_not_append_settlement() {
    let (store, service) = fixture_service("mch-wrong").await;
    let err = service
        .handle("wechat", "bind-public-1", notification())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_MERCHANT_MISMATCH");
    assert!(store.outbox_events().await.is_empty());
}

#[tokio::test]
async fn duplicate_callback_appends_one_outbox_event() {
    let (store, service) = fixture_service("mch-1").await;
    service
        .handle("wechat", "bind-public-1", notification())
        .await
        .unwrap();
    service
        .handle("wechat", "bind-public-1", notification())
        .await
        .unwrap();
    let events = store.outbox_events().await;
    assert_eq!(events.len(), 2);
    assert_eq!(
        events
            .iter()
            .filter(|e| e.name == "payment.settled")
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| e.name == forge_jobs::TOPIC_JOB_ENQUEUE_REQUESTED)
            .count(),
        1
    );
}

#[tokio::test]
async fn callback_cannot_settle_an_attempt_from_another_binding() {
    let (store, service) = fixture_service("mch-1").await;
    let err = service
        .handle("wechat", "bind-public-2", notification())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_NOT_FOUND");
    assert!(store.outbox_events().await.is_empty());
}

#[tokio::test]
async fn a_late_notification_for_a_paid_attempt_is_a_duplicate_without_another_settlement() {
    let (store, service) = fixture_service("mch-1").await;
    service
        .handle("wechat", "bind-public-1", notification())
        .await
        .unwrap();

    service
        .handle("wechat", "bind-public-1", notification_with_id("evt-2"))
        .await
        .unwrap();

    let events = store.outbox_events().await;
    assert_eq!(events.len(), 2);
    assert_eq!(
        events
            .iter()
            .filter(|e| e.name == "payment.settled")
            .count(),
        1
    );
    let notification = retained_notification(&store, "evt-2").await;
    assert_eq!(
        notification.status,
        forge_module_payment_api::PaymentNotificationStatus::Duplicate
    );
}

async fn fixture_refund_service(
    refund_status: &str,
    amount_minor: i64,
    attempt_status: PaymentAttemptStatus,
) -> (Arc<MemoryPaymentStore>, PaymentWebhookService) {
    let (store, _) = fixture_service("mch-1").await;
    store
        .transition_attempt(
            "acme",
            &PaymentAttemptId::new("attempt-1"),
            PaymentAttemptStatus::Pending,
            attempt_status,
            50,
        )
        .await
        .unwrap();
    store
        .create_refund(PaymentRefundRecord {
            id: PaymentRefundId::new("refund-1"),
            tenant_id: "acme".into(),
            attempt_id: PaymentAttemptId::new("attempt-1"),
            out_refund_no: "refund_1".into(),
            amount_minor,
            currency: "CNY".into(),
            status: PaymentRefundStatus::Pending,
            provider_refund_id: None,
            idempotency_key: "refund-idem-1".into(),
            request_sha256: "refund-hash-1".into(),
            failure_code: None,
            failure_message: None,
            created_at_unix: 50,
            updated_at_unix: 50,
        })
        .await
        .unwrap();
    let integration_snapshot = integration_fixture();
    let method = PaymentMethodRecord {
        id: PaymentMethodId::new("pm-1"),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "Native".into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    };
    let binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "bind-public-1".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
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
                    binding_public_id: "bind-public-1".into(),
                    provider: ProviderKey::wechat(),
                    scene: PaymentScene::WechatNative,
                    application: integration_snapshot.applications[0].clone(),
                    merchant: integration_snapshot.merchants[0].clone(),
                    merchant_key_version_id: "merchant-1:1".into(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                adapter: Arc::new(NotifyAdapter {
                    merchant_id: "mch-1".into(),
                }),
            }],
            vec![PaymentBindingRuntime {
                binding,
                context: NotificationContext {
                    tenant_product_id: None,
                    tenant_id: "acme".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "bind-public-1".into(),
                    provider: ProviderKey::wechat(),
                    application: integration_snapshot.applications[0].clone(),
                    merchant: integration_snapshot.merchants[0].clone(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                verifier: Arc::new(NotifyAdapter {
                    merchant_id: "mch-1".into(),
                }),
                refund_verifier: Some(Arc::new(FakeRefundVerifier {
                    merchant_id: "mch-1".into(),
                    amount_minor,
                    total_amount_minor: 100,
                    refund_status: refund_status.into(),
                    out_refund_no: "refund_1".into(),
                })),
            }],
        ))
        .await
        .unwrap();
    let service = PaymentWebhookService::new(
        store.clone(),
        runtime,
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(10))),
    );
    (store, service)
}

#[tokio::test]
async fn refund_notification_applies_success() {
    let (store, service) = fixture_refund_service("SUCCESS", 100, PaymentAttemptStatus::Paid).await;
    service
        .handle_refund(
            "wechat",
            "bind-public-1",
            notification_with_id("refund-evt-1"),
        )
        .await
        .unwrap();
    let refund = store
        .get_refund("acme", &PaymentRefundId::new("refund-1"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(refund.status, PaymentRefundStatus::Succeeded);
    assert_eq!(
        store
            .get_attempt("acme", &PaymentAttemptId::new("attempt-1"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Refunded
    );
}

#[tokio::test]
async fn refund_notification_is_idempotent() {
    let (store, service) = fixture_refund_service("SUCCESS", 100, PaymentAttemptStatus::Paid).await;
    service
        .handle_refund(
            "wechat",
            "bind-public-1",
            notification_with_id("refund-evt-1"),
        )
        .await
        .unwrap();
    let first = store
        .get_refund("acme", &PaymentRefundId::new("refund-1"))
        .await
        .unwrap()
        .unwrap()
        .updated_at_unix;
    service
        .handle_refund(
            "wechat",
            "bind-public-1",
            notification_with_id("refund-evt-2"),
        )
        .await
        .unwrap();
    let second = store
        .get_refund("acme", &PaymentRefundId::new("refund-1"))
        .await
        .unwrap()
        .unwrap()
        .updated_at_unix;
    assert_eq!(first, second);
}

#[tokio::test]
async fn refund_notification_for_other_binding_is_rejected() {
    let (_, service) = fixture_refund_service("SUCCESS", 100, PaymentAttemptStatus::Paid).await;
    let err = service
        .handle_refund(
            "wechat",
            "bind-public-2",
            notification_with_id("refund-evt-1"),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_NOT_FOUND");
}

#[tokio::test]
async fn refund_notification_amount_mismatch_is_rejected() {
    let (store, _service) = fixture_refund_service("SUCCESS", 50, PaymentAttemptStatus::Paid).await;
    // Override verifier amount via a second service would be heavy; mutate refund and use
    // a verifier that reports 99 against local 50.
    let integration_snapshot = integration_fixture();
    let binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "bind-public-1".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
    let runtime = Arc::new(PaymentRuntime::empty());
    runtime
        .replace(PaymentRuntimeSnapshot::candidate(
            1,
            "acme",
            vec![],
            vec![PaymentBindingRuntime {
                binding,
                context: NotificationContext {
                    tenant_product_id: None,
                    tenant_id: "acme".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "bind-public-1".into(),
                    provider: ProviderKey::wechat(),
                    application: integration_snapshot.applications[0].clone(),
                    merchant: integration_snapshot.merchants[0].clone(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                verifier: Arc::new(NotifyAdapter {
                    merchant_id: "mch-1".into(),
                }),
                refund_verifier: Some(Arc::new(FakeRefundVerifier {
                    merchant_id: "mch-1".into(),
                    amount_minor: 99,
                    total_amount_minor: 100,
                    refund_status: "SUCCESS".into(),
                    out_refund_no: "refund_1".into(),
                })),
            }],
        ))
        .await
        .unwrap();
    let service = PaymentWebhookService::new(
        store.clone(),
        runtime,
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(10))),
    );
    let err = service
        .handle_refund(
            "wechat",
            "bind-public-1",
            notification_with_id("refund-evt-1"),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_AMOUNT_MISMATCH");
    assert_eq!(
        store
            .get_refund("acme", &PaymentRefundId::new("refund-1"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentRefundStatus::Pending
    );
}

#[tokio::test]
async fn refund_abnormal_then_success_recovers() {
    let (store, service) =
        fixture_refund_service("ABNORMAL", 100, PaymentAttemptStatus::Paid).await;
    service
        .handle_refund(
            "wechat",
            "bind-public-1",
            notification_with_id("refund-evt-1"),
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .get_refund("acme", &PaymentRefundId::new("refund-1"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentRefundStatus::Failed
    );
    assert!(
        !store.outbox_events().await.is_empty(),
        "ABNORMAL must enqueue a refund reconcile job"
    );

    let integration_snapshot = integration_fixture();
    let binding = PaymentBindingRecord {
        id: PaymentBindingId::new("binding-1"),
        public_id: "bind-public-1".into(),
        tenant_id: "acme".into(),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        enabled: true,
    };
    let runtime = Arc::new(PaymentRuntime::empty());
    runtime
        .replace(PaymentRuntimeSnapshot::candidate(
            1,
            "acme",
            vec![],
            vec![PaymentBindingRuntime {
                binding,
                context: NotificationContext {
                    tenant_product_id: None,
                    tenant_id: "acme".into(),
                    binding_id: "binding-1".into(),
                    binding_public_id: "bind-public-1".into(),
                    provider: ProviderKey::wechat(),
                    application: integration_snapshot.applications[0].clone(),
                    merchant: integration_snapshot.merchants[0].clone(),
                    config_version: 1,
                    trust_keys: Vec::new(),
                },
                verifier: Arc::new(NotifyAdapter {
                    merchant_id: "mch-1".into(),
                }),
                refund_verifier: Some(Arc::new(FakeRefundVerifier {
                    merchant_id: "mch-1".into(),
                    amount_minor: 100,
                    total_amount_minor: 100,
                    refund_status: "SUCCESS".into(),
                    out_refund_no: "refund_1".into(),
                })),
            }],
        ))
        .await
        .unwrap();
    let service = PaymentWebhookService::new(
        store.clone(),
        runtime,
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(20))),
    );
    service
        .handle_refund(
            "wechat",
            "bind-public-1",
            notification_with_id("refund-evt-2"),
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .get_refund("acme", &PaymentRefundId::new("refund-1"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentRefundStatus::Succeeded
    );
}

#[tokio::test]
async fn late_callback_for_expired_attempt_is_rejected() {
    let (store, service) = fixture_service("mch-1").await;
    store
        .transition_attempt(
            "acme",
            &PaymentAttemptId::new("attempt-1"),
            PaymentAttemptStatus::Pending,
            PaymentAttemptStatus::Expired,
            100,
        )
        .await
        .unwrap();
    let err = service
        .handle("wechat", "bind-public-1", notification())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_CONFLICT");
    assert!(store.outbox_events().await.is_empty());
    let notification = retained_notification(&store, "evt-1").await;
    assert_eq!(
        notification.status,
        forge_module_payment_api::PaymentNotificationStatus::Rejected
    );
    assert_eq!(
        notification.error_code.as_deref(),
        Some("PAYMENT_LATE_CALLBACK")
    );
}

#[tokio::test]
async fn callback_is_rate_limited_by_binding() {
    let (store, service) = fixture_service("mch-1").await;
    let service = service
        .with_rate_limiter(Arc::new(MemoryPaymentRateLimiter::new(Arc::new(
            FixedClock,
        ))))
        .with_rate_limits(PaymentRateLimits {
            create_per_minute: 10,
            refund_per_minute: 5,
            webhook_per_minute: 2,
        });
    service
        .handle(
            "wechat",
            "bind-public-1",
            notification_with_id("evt-rate-1"),
        )
        .await
        .unwrap();
    // Second call is a duplicate event path after first settle 鈥?still counts as a hit.
    let _ = service
        .handle(
            "wechat",
            "bind-public-1",
            notification_with_id("evt-rate-2"),
        )
        .await;
    let err = service
        .handle(
            "wechat",
            "bind-public-1",
            notification_with_id("evt-rate-3"),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_RATE_LIMITED");
    let _ = store;
}

use forge_module_payment::*;
