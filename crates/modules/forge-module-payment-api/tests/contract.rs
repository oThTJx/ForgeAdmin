use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    ClientContext, ClientType, CreatePaymentInput, PayableRef, PayableSnapshot, PaymentAction,
    PaymentAttemptStatus, PaymentMethodId, PaymentMethodView, PaymentNotificationStatus,
    PaymentRefundStatus, PaymentScene, PaymentStatus,
};

fn fixture_create_input() -> CreatePaymentInput {
    CreatePaymentInput {
        payable: PayableRef {
            source: "orders".into(),
            payable_id: "o1".into(),
        },
        method_id: PaymentMethodId::new("pm_wechat_native"),
        idempotency_key: "idem-1".into(),
        client_context: ClientContext {
            client_type: ClientType::Web,
            client_ip: None,
            return_url: None,
        },
    }
}

fn fixture_payment_method_with_return_urls(allowed_return_urls: Vec<&str>) -> PaymentMethodView {
    PaymentMethodView {
        id: PaymentMethodId::new("pm_wechat_native"),
        tenant_id: "acme".into(),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        display_name: "WeChat Native".into(),
        allowed_return_urls: allowed_return_urls
            .into_iter()
            .map(str::to_string)
            .collect(),
        enabled: true,
        config_version: 1,
    }
}

#[test]
fn payable_requires_positive_amount_and_iso_currency() {
    assert!(PayableSnapshot::new("orders", "o1", 100, "CNY", true).is_ok());
    assert!(PayableSnapshot::new("orders", "o1", 0, "CNY", true).is_err());
    assert!(PayableSnapshot::new("orders", "o1", 100, "cny", true).is_err());
}

#[test]
fn actions_serialize_as_tagged_objects() {
    let value = serde_json::to_value(PaymentAction::QrCodeUrl {
        url: "weixin://x".into(),
    })
    .unwrap();
    assert_eq!(value["kind"], "qr_code_url");
    assert_eq!(value["url"], "weixin://x");
}

#[test]
fn create_input_has_no_client_amount_or_merchant_order_field() {
    let value = serde_json::to_value(fixture_create_input()).unwrap();
    assert!(value.get("amount_cents").is_none());
    assert!(value.get("out_trade_no").is_none());
}

#[test]
fn return_url_must_match_an_exact_https_allowlist_entry() {
    let method = fixture_payment_method_with_return_urls(vec!["https://shop.example/cb"]);
    assert!(method.allow_return_url("https://shop.example/cb").is_ok());
    assert!(method
        .allow_return_url("https://shop.example.evil/cb")
        .is_err());
    assert!(method.allow_return_url("http://shop.example/cb").is_err());
}

#[test]
fn payment_status_uses_stable_wire_values() {
    assert_eq!(
        serde_json::to_string(&PaymentStatus::Unknown).unwrap(),
        "\"unknown\""
    );
}

#[test]
fn scene_and_status_wire_values_roundtrip() {
    assert_eq!(
        PaymentScene::parse("wechat_native").unwrap(),
        PaymentScene::WechatNative
    );
    assert_eq!(
        PaymentAttemptStatus::parse("unknown").unwrap(),
        PaymentAttemptStatus::Unknown
    );
    assert_eq!(PaymentAttemptStatus::Unknown.as_str(), "unknown");
    assert_eq!(
        PaymentNotificationStatus::parse("orphaned").unwrap(),
        PaymentNotificationStatus::Orphaned
    );
    assert_eq!(
        PaymentRefundStatus::parse("succeeded").unwrap(),
        PaymentRefundStatus::Succeeded
    );
}
