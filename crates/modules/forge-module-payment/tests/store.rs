use forge_module_integrations_api::ProviderKey;
use forge_module_payment::{
    CreateAttemptResult, MemoryPaymentStore, PaymentAttemptRecord, PaymentBindingRecord,
    PaymentStore,
};
use forge_module_payment_api::{
    PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId, PaymentScene,
};

fn fixture_attempt() -> PaymentAttemptRecord {
    PaymentAttemptRecord {
        id: PaymentAttemptId::new("attempt-1"),
        tenant_id: "acme".into(),
        method_id: PaymentMethodId::new("method-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        binding_id: PaymentBindingId::new("binding-1"),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        merchant_key_version_id: "key-1".into(),
        config_version: 1,
        source: "orders".into(),
        payable_id: "order-1".into(),
        out_trade_no: "pay-1".into(),
        amount_minor: 100,
        currency: "CNY".into(),
        status: PaymentAttemptStatus::Created,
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

#[tokio::test]
async fn duplicate_create_returns_existing_attempt() {
    let store = MemoryPaymentStore::new();
    let first = store.create_attempt(fixture_attempt()).await.unwrap();
    let second = store.create_attempt(fixture_attempt()).await.unwrap();
    assert!(matches!(first, CreateAttemptResult::Created(_)));
    assert!(matches!(second, CreateAttemptResult::Existing(_)));
}

#[tokio::test]
async fn same_idempotency_key_with_different_request_conflicts() {
    let store = MemoryPaymentStore::new();
    store.create_attempt(fixture_attempt()).await.unwrap();
    let mut changed = fixture_attempt();
    changed.id = PaymentAttemptId::new("attempt-2");
    changed.out_trade_no = "pay-2".into();
    changed.request_sha256 = "hash-2".into();
    let err = store.create_attempt(changed).await.unwrap_err();
    assert!(err.contains("PAYMENT_IDEMPOTENCY_CONFLICT"));
}

#[tokio::test]
async fn stale_state_update_conflicts() {
    let store = MemoryPaymentStore::new();
    store.create_attempt(fixture_attempt()).await.unwrap();
    let err = store
        .transition_attempt(
            "acme",
            &PaymentAttemptId::new("attempt-1"),
            PaymentAttemptStatus::Pending,
            PaymentAttemptStatus::Paid,
            2,
        )
        .await
        .unwrap_err();
    assert!(err.contains("PAYMENT_STATE_CONFLICT"));
}

#[tokio::test]
async fn tenant_ids_are_derived_from_configured_bindings() {
    let store = MemoryPaymentStore::new();
    for (binding_id, public_id, tenant_id) in [
        ("binding-1", "public-1", "acme"),
        ("binding-2", "public-2", "globex"),
        ("binding-3", "public-3", "acme"),
    ] {
        store
            .upsert_binding(PaymentBindingRecord {
                id: PaymentBindingId::new(binding_id),
                public_id: public_id.into(),
                tenant_id: tenant_id.into(),
                application_id: "app-1".into(),
                merchant_credential_id: "merchant-1".into(),
                enabled: true,
            })
            .await
            .unwrap();
    }
    assert_eq!(
        store.list_tenant_ids().await.unwrap(),
        vec!["acme".to_string(), "globex".to_string()]
    );
}

#[tokio::test]
async fn duplicate_merchant_order_number_is_not_inserted_twice() {
    let store = MemoryPaymentStore::new();
    store.create_attempt(fixture_attempt()).await.unwrap();
    let mut changed = fixture_attempt();
    changed.id = PaymentAttemptId::new("attempt-2");
    changed.idempotency_key = "idem-2".into();
    changed.request_sha256 = "hash-2".into();

    let result = store.create_attempt(changed).await;

    assert!(
        result.is_err(),
        "a duplicate out_trade_no must not create a second row"
    );
}

#[tokio::test]
async fn binding_ids_cannot_be_taken_over_by_another_tenant() {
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

    let err = store
        .upsert_binding(PaymentBindingRecord {
            id: PaymentBindingId::new("binding-1"),
            public_id: "public-2".into(),
            tenant_id: "globex".into(),
            application_id: "app-1".into(),
            merchant_credential_id: "merchant-1".into(),
            enabled: true,
        })
        .await
        .unwrap_err();

    assert!(err.contains("PAYMENT_TENANT_CONFLICT"));
}
