use forge_module_integrations_api::ProviderKey;
use forge_module_payment::{
    MemoryPaymentStore, PaymentBindingRecord, PaymentMethodRecord, PaymentStore,
};
use forge_module_payment_api::{PaymentBindingId, PaymentMethodId, PaymentScene};

#[tokio::test]
async fn duplicate_method_scene_is_rejected_per_binding() {
    let store = MemoryPaymentStore::new();
    store
        .upsert_binding(PaymentBindingRecord {
            id: PaymentBindingId::new("binding-1"),
            public_id: "public-1".into(),
            tenant_id: "acme".into(),
            application_id: "app-1".into(),
            merchant_credential_id: "merchant-1".into(),
            enabled: true,
        })
        .await
        .unwrap();
    let method = |id: &str| PaymentMethodRecord {
        id: PaymentMethodId::new(id),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: id.into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    };
    store.upsert_method(method("pm-1")).await.unwrap();
    let err = store.upsert_method(method("pm-2")).await.unwrap_err();
    assert_eq!(err, "PAYMENT_METHOD_SCENE_DUPLICATE");
}
