use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationCatalog,
    IntegrationFuture, IntegrationSnapshot, MerchantCredential, MerchantCredentialId, ProviderKey,
};
use forge_module_payment::{
    MemoryPaymentStore, PaymentAttemptRecord, PaymentBindingRecord, PaymentClock,
    PaymentIdGenerator, PaymentMethodRecord, PaymentStore, PaymentWebhookService,
};
use forge_module_payment_api::{
    AdapterCapabilities, PaymentAdapter, PaymentAdapterRegistry, PaymentAttemptId,
    PaymentAttemptStatus, PaymentBindingId, PaymentContext, PaymentFuture, PaymentMethodId,
    PaymentScene, RawNotification, VerifiedNotification,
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

struct Catalog(IntegrationSnapshot);
impl IntegrationCatalog for Catalog {
    fn load_snapshot<'a>(
        &'a self,
        _tenant_id: &'a str,
    ) -> IntegrationFuture<'a, IntegrationSnapshot> {
        Box::pin(async { Ok(self.0.clone()) })
    }

    fn load_application<'a>(
        &'a self,
        id: &'a ApplicationId,
    ) -> IntegrationFuture<'a, Option<IntegrationApplication>> {
        Box::pin(async move { Ok(self.0.application(id).cloned()) })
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
        _raw: RawNotification,
    ) -> PaymentFuture<'a, VerifiedNotification> {
        Box::pin(async move {
            Ok(VerifiedNotification {
                provider_event_id: "evt-1".into(),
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

fn fixture_catalog() -> Arc<dyn IntegrationCatalog> {
    Arc::new(Catalog(IntegrationSnapshot {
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
    }))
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
    let adapters = Arc::new(
        PaymentAdapterRegistry::new(vec![Arc::new(NotifyAdapter {
            merchant_id: merchant_id.into(),
        })])
        .unwrap(),
    );
    let service = PaymentWebhookService::new(
        store.clone(),
        adapters,
        fixture_catalog(),
        Arc::new(FixedClock),
        Arc::new(SequentialIds(AtomicU64::new(10))),
    );
    (store, service)
}

fn notification() -> RawNotification {
    RawNotification {
        headers: Default::default(),
        query: Default::default(),
        body: br#"{"id":"evt-1"}"#.to_vec(),
        received_at_unix: 100,
    }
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
    assert_eq!(store.outbox_events().await.len(), 1);
}
