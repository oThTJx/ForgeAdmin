use forge_module_integrations_api::ProviderKey;
use forge_module_payment::{
    CreateAttemptResult, MemoryPaymentStore, PaymentAttemptRecord, PaymentBindingRecord,
    PaymentConfigScope, PaymentMethodRecord, PaymentNotificationRecord, PaymentRefundRecord,
};
use forge_module_payment_api::{
    PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId,
    PaymentNotificationId, PaymentNotificationStatus, PaymentRefundId, PaymentRefundStatus,
    PaymentScene,
};
use serde_json::json;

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
            .upsert_binding(
                &PaymentConfigScope::tenant(tenant_id).unwrap(),
                PaymentBindingRecord {
                    id: PaymentBindingId::new(binding_id),
                    public_id: public_id.into(),
                    tenant_id: tenant_id.into(),
                    application_id: "app-1".into(),
                    merchant_credential_id: "merchant-1".into(),
                    enabled: true,
                },
            )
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
        .upsert_binding(
            &PaymentConfigScope::tenant("acme").unwrap(),
            PaymentBindingRecord {
                id: PaymentBindingId::new("binding-1"),
                public_id: "public-1".into(),
                tenant_id: "acme".into(),
                application_id: "app-1".into(),
                merchant_credential_id: "merchant-1".into(),
                enabled: true,
            },
        )
        .await
        .unwrap();

    let err = store
        .upsert_binding(
            &PaymentConfigScope::tenant("globex").unwrap(),
            PaymentBindingRecord {
                id: PaymentBindingId::new("binding-1"),
                public_id: "public-2".into(),
                tenant_id: "globex".into(),
                application_id: "app-1".into(),
                merchant_credential_id: "merchant-1".into(),
                enabled: true,
            },
        )
        .await
        .unwrap_err();

    assert!(err.contains("PAYMENT_TENANT_CONFLICT"));
}

#[tokio::test]
async fn binding_and_method_scopes_are_exact_and_isolated() {
    let store = MemoryPaymentStore::new();
    let deployment = PaymentConfigScope::Deployment;
    let tenant = PaymentConfigScope::tenant("acme").unwrap();
    let product_a1 = PaymentConfigScope::tenant_product("acme", "tp-1").unwrap();
    let product_a2 = PaymentConfigScope::tenant_product("acme", "tp-2").unwrap();

    for (scope, id, public_id) in [
        (&deployment, "binding-dep", "pub-dep"),
        (&tenant, "binding-ten", "pub-ten"),
        (&product_a1, "binding-tp1", "pub-tp1"),
        (&product_a2, "binding-tp2", "pub-tp2"),
    ] {
        store
            .upsert_binding(
                scope,
                PaymentBindingRecord {
                    id: PaymentBindingId::new(id),
                    public_id: public_id.into(),
                    tenant_id: scope.record_tenant_id().into(),
                    application_id: format!("app-{id}"),
                    merchant_credential_id: format!("mch-{id}"),
                    enabled: true,
                },
            )
            .await
            .unwrap();
    }

    for (scope, expected) in [
        (&deployment, "binding-dep"),
        (&tenant, "binding-ten"),
        (&product_a1, "binding-tp1"),
        (&product_a2, "binding-tp2"),
    ] {
        let rows = store.list_bindings(scope).await.unwrap();
        assert_eq!(rows.len(), 1, "scope {}", scope.as_str());
        assert_eq!(rows[0].id.as_str(), expected);
    }
    assert!(store
        .get_binding(&product_a1, &PaymentBindingId::new("binding-tp2"))
        .await
        .unwrap()
        .is_none());
    assert!(store
        .get_binding(&product_a1, &PaymentBindingId::new("binding-ten"))
        .await
        .unwrap()
        .is_none());

    // Binding ids remain globally unique: same id in another scope conflicts.
    let err = store
        .upsert_binding(
            &product_a2,
            PaymentBindingRecord {
                id: PaymentBindingId::new("binding-tp1"),
                public_id: "pub-cross".into(),
                tenant_id: "acme".into(),
                application_id: "app-cross".into(),
                merchant_credential_id: "mch-cross".into(),
                enabled: true,
            },
        )
        .await
        .unwrap_err();
    assert!(err.contains("PAYMENT_TENANT_CONFLICT"));

    let method_tp1 = PaymentMethodRecord {
        id: PaymentMethodId::new("pm-tp1"),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-tp1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "TP1".into(),
        allowed_return_urls: Vec::new(),
        enabled: true,
        config_version: 1,
    };
    store
        .upsert_method(&product_a1, method_tp1.clone())
        .await
        .unwrap();
    assert_eq!(
        store
            .get_method(&product_a1, &PaymentMethodId::new("pm-tp1"))
            .await
            .unwrap()
            .map(|method| method.id.as_str().to_string()),
        Some("pm-tp1".into())
    );
    assert!(store
        .get_method(&product_a2, &PaymentMethodId::new("pm-tp1"))
        .await
        .unwrap()
        .is_none());
    assert!(store.list_methods(&product_a2).await.unwrap().is_empty());
    assert!(store.list_methods(&tenant).await.unwrap().is_empty());
    assert_eq!(store.list_methods(&product_a1).await.unwrap().len(), 1);

    // Method ids remain globally unique across config scopes.
    let mut cross = method_tp1;
    cross.binding_id = PaymentBindingId::new("binding-tp2");
    let err = store.upsert_method(&product_a2, cross).await.unwrap_err();
    assert!(err.contains("PAYMENT_TENANT_CONFLICT"));
}

#[tokio::test]
async fn payment_health_counts_stuck_rows() {
    let store = MemoryPaymentStore::new();
    let mut pending = fixture_attempt();
    pending.id = PaymentAttemptId::new("pending-1");
    pending.out_trade_no = "pay-pending".into();
    pending.idempotency_key = "idem-pending".into();
    pending.status = PaymentAttemptStatus::Pending;
    pending.created_at_unix = 100;
    store.create_attempt(pending).await.unwrap();

    let mut unknown = fixture_attempt();
    unknown.id = PaymentAttemptId::new("unknown-1");
    unknown.out_trade_no = "pay-unknown".into();
    unknown.idempotency_key = "idem-unknown".into();
    unknown.payable_id = "order-2".into();
    unknown.status = PaymentAttemptStatus::Unknown;
    unknown.created_at_unix = 2_000;
    store.create_attempt(unknown).await.unwrap();

    let mut paid = fixture_attempt();
    paid.id = PaymentAttemptId::new("paid-1");
    paid.out_trade_no = "pay-paid".into();
    paid.idempotency_key = "idem-paid".into();
    paid.payable_id = "order-3".into();
    paid.status = PaymentAttemptStatus::Paid;
    paid.created_at_unix = 50;
    store.create_attempt(paid).await.unwrap();

    store
        .create_refund(PaymentRefundRecord {
            id: PaymentRefundId::new("refund-1"),
            tenant_id: "acme".into(),
            attempt_id: PaymentAttemptId::new("paid-1"),
            out_refund_no: "refund-trade-1".into(),
            amount_minor: 10,
            currency: "CNY".into(),
            status: PaymentRefundStatus::Pending,
            provider_refund_id: None,
            idempotency_key: "ridem-1".into(),
            request_sha256: "rhash".into(),
            failure_code: None,
            failure_message: None,
            created_at_unix: 100,
            updated_at_unix: 100,
        })
        .await
        .unwrap();

    store
        .create_notification(PaymentNotificationRecord {
            id: PaymentNotificationId::new("n1"),
            tenant_id: "acme".into(),
            binding_id: PaymentBindingId::new("binding-1"),
            attempt_id: None,
            provider_event_id: "evt-1".into(),
            event_type: "paid".into(),
            payload_sha256: "phash".into(),
            sanitized_payload_json: json!({}),
            status: PaymentNotificationStatus::Verified,
            error_code: None,
            error_message: None,
            verified_at_unix: Some(2_950),
            processed_at_unix: None,
            created_at_unix: 2_950,
        })
        .await
        .unwrap();

    let health = store.payment_health("acme", 3_000).await.unwrap();
    assert_eq!(health.pending_over_35m, 1);
    assert_eq!(health.unknown_over_15m, 1);
    assert_eq!(health.refund_pending_over_30m, 1);
    assert_eq!(health.notifications_last_hour, 1);
}

use forge_module_payment::*;
