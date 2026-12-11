use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationSnapshot,
    MerchantCredential, MerchantCredentialId, ProviderKey,
};
use forge_module_payment::{
    MemoryPaymentStore, PaymentAttemptRecord, PaymentBindingRecord, PaymentBindingRuntime,
    PaymentClock, PaymentIdGenerator, PaymentMethodRecord, PaymentMethodRuntime, PaymentRuntime,
    PaymentRuntimeSnapshot, PaymentStore, PaymentWebhookService,
};
use forge_module_payment_api::{
    AdapterCapabilities, PaymentAdapter, PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId,
    PaymentContext, PaymentFuture, PaymentMethodId, PaymentNotificationVerifier, PaymentScene,
    RawNotification, VerifiedNotification,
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
        _context: &'a forge_module_payment_api::NotificationContext,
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
    store
        .upsert_binding(PaymentBindingRecord {
            id: PaymentBindingId::new("binding-1"),
            public_id: "bind-public-1".into(),
            tenant_id: "acme".into(),
            application_id: "app-1".into(),
            merchant_credential_id: "merchant-1".into(),
            enabled: true,
        })
        .await
        .unwrap();
    store
        .upsert_binding(PaymentBindingRecord {
            id: PaymentBindingId::new("binding-2"),
            public_id: "bind-public-2".into(),
            tenant_id: "acme".into(),
            application_id: "app-1".into(),
            merchant_credential_id: "merchant-1".into(),
            enabled: true,
        })
        .await
        .unwrap();
    store
        .upsert_method(PaymentMethodRecord {
            id: PaymentMethodId::new("pm-1"),
            tenant_id: "acme".into(),
            binding_id: PaymentBindingId::new("binding-1"),
            provider: ProviderKey::wechat(),
            scene: PaymentScene::WechatNative,
            display_name: "Native".into(),
            allowed_return_urls: Vec::new(),
            enabled: true,
            config_version: 1,
        })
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
                },
                PaymentBindingRuntime {
                    binding: second_binding,
                    context: forge_module_payment_api::NotificationContext {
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
    let notification = store
        .get_notification(&PaymentBindingId::new("binding-1"), "evt-2")
        .await
        .unwrap()
        .expect("late notification is retained");
    assert_eq!(
        notification.status,
        forge_module_payment_api::PaymentNotificationStatus::Duplicate
    );
}
