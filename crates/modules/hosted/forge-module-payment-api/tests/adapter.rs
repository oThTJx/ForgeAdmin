use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use forge_module_payment_api::{
    AdapterCapabilities, PaymentAdapter, PaymentAdapterRegistry, PaymentContext, PaymentError,
    PaymentFuture, PaymentScene,
};
use std::sync::Arc;

struct FakeAdapter {
    scene: PaymentScene,
}

impl PaymentAdapter for FakeAdapter {
    fn scene(&self) -> PaymentScene {
        self.scene
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            create_order: true,
            query_order: true,
            verify_notification: true,
            close_order: true,
            create_refund: false,
            query_refund: false,
        }
    }
}

fn fixture_context() -> PaymentContext {
    PaymentContext {
        tenant_id: "acme".into(),
        tenant_product_id: None,
        binding_id: "binding_1".into(),
        binding_public_id: "bind_public_1".into(),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        application: IntegrationApplication {
            id: ApplicationId::new("app_mnp"),
            tenant_id: "acme".into(),
            connection_id: "conn_app".into(),
            provider: ProviderKey::wechat(),
            app_type: IntegrationApplicationType::WechatMiniProgram,
            app_id: "wx_mnp".into(),
            display_name: "Mini Program".into(),
            enabled: true,
            config_version: 1,
        },
        merchant: MerchantCredential {
            id: MerchantCredentialId::new("merchant_1"),
            tenant_id: "acme".into(),
            connection_id: "conn_merchant".into(),
            provider: ProviderKey::wechat(),
            merchant_id: "mch_1".into(),
            display_name: "Merchant".into(),
            enabled: true,
            config_version: 1,
        },
        merchant_key_version_id: "key_v1".into(),
        config_version: 1,
        trust_keys: Vec::new(),
    }
}

#[test]
fn duplicate_adapter_scene_is_rejected() {
    let err = PaymentAdapterRegistry::new(vec![
        Arc::new(FakeAdapter {
            scene: PaymentScene::WechatNative,
        }),
        Arc::new(FakeAdapter {
            scene: PaymentScene::WechatNative,
        }),
    ])
    .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_DUPLICATE_ADAPTER");
}

#[tokio::test]
async fn unsupported_capability_is_not_reported_as_success() {
    let adapter = FakeAdapter {
        scene: PaymentScene::WechatNative,
    };
    let context = fixture_context();
    let result = adapter.create_refund(&context, &Default::default()).await;
    assert!(matches!(
        result,
        Err(PaymentError::UnsupportedCapability(_))
    ));
}

#[test]
fn registry_requires_registered_scene() {
    let registry = PaymentAdapterRegistry::new(vec![Arc::new(FakeAdapter {
        scene: PaymentScene::WechatNative,
    })])
    .unwrap();
    assert!(registry.get(PaymentScene::WechatNative).is_some());
    assert!(registry.get(PaymentScene::AlipayPage).is_none());
}

#[allow(dead_code)]
fn assert_future_type(_: PaymentFuture<'static, ()>) {}
