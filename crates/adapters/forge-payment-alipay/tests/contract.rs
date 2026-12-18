use base64::Engine;
use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use forge_module_payment_api::{
    ClientContext, ClientType, NotificationContext, PaymentAction, PaymentAdapter, PaymentClose,
    PaymentContext, PaymentFuture, PaymentNotificationVerifier, PaymentOrderRequest, PaymentQuery,
    PaymentScene, RawNotification,
};
use forge_payment_alipay::{
    AlipayAdapter, AlipayCredentials, AlipayHttpRequest, AlipayHttpResponse, AlipayTransport,
};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use rsa::{Pkcs1v15Sign, RsaPrivateKey, RsaPublicKey};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

struct Keys {
    private_b64: String,
    public_b64: String,
    private: RsaPrivateKey,
}

fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let mut rng = rand::thread_rng();
        let private = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let public = RsaPublicKey::from(&private);
        Keys {
            private_b64: base64::engine::general_purpose::STANDARD
                .encode(private.to_pkcs8_der().unwrap().as_bytes()),
            public_b64: base64::engine::general_purpose::STANDARD
                .encode(public.to_public_key_der().unwrap().as_bytes()),
            private,
        }
    })
}

struct MockTransport {
    body: Vec<u8>,
}

impl AlipayTransport for MockTransport {
    fn send<'a>(&'a self, _request: AlipayHttpRequest) -> PaymentFuture<'a, AlipayHttpResponse> {
        Box::pin(async move {
            Ok(AlipayHttpResponse {
                status: 200,
                body: self.body.clone(),
            })
        })
    }
}

fn fixture_context(scene: PaymentScene) -> PaymentContext {
    PaymentContext {
        tenant_id: "acme".into(),
        tenant_product_id: None,
        binding_id: "binding-1".into(),
        binding_public_id: "binding-public-1".into(),
        provider: ProviderKey::alipay(),
        scene,
        application: IntegrationApplication {
            id: ApplicationId::new("app-1"),
            tenant_id: "acme".into(),
            connection_id: "conn-app".into(),
            provider: ProviderKey::alipay(),
            app_type: IntegrationApplicationType::AlipayApplication,
            app_id: "ali-app".into(),
            display_name: "Alipay application".into(),
            enabled: true,
            config_version: 1,
        },
        merchant: MerchantCredential {
            id: MerchantCredentialId::new("merchant-1"),
            tenant_id: "acme".into(),
            connection_id: "conn-merchant".into(),
            provider: ProviderKey::alipay(),
            merchant_id: "seller-1".into(),
            display_name: "Alipay seller".into(),
            enabled: true,
            config_version: 1,
        },
        merchant_key_version_id: "merchant-1:1".into(),
        config_version: 1,
        trust_keys: Vec::new(),
    }
}

fn fixture_notification_context() -> NotificationContext {
    fixture_context(PaymentScene::AlipayPage).notification_context()
}

fn adapter(scene: PaymentScene, response_key: &str, response_node: &str) -> AlipayAdapter {
    let digest = Sha256::digest(response_node.as_bytes());
    let signature = keys()
        .private
        .sign(Pkcs1v15Sign::new::<Sha256>(), &digest)
        .unwrap();
    let signature = base64::engine::general_purpose::STANDARD.encode(signature);
    let body = format!(r#"{{"{response_key}":{response_node},"sign":"{signature}"}}"#).into_bytes();
    AlipayAdapter::from_credentials(
        AlipayCredentials {
            app_id: "ali-app".into(),
            merchant_id: "seller-1".into(),
            private_key: keys().private_b64.clone(),
            alipay_public_keys: vec![keys().public_b64.clone()],
            app_cert_sn: None,
            root_cert_sn: None,
            gateway_url: "https://openapi.alipay.com/gateway.do".into(),
            notify_url: "https://example.com/webhooks/payment/alipay/binding-public-1".into(),
            sandbox: false,
        },
        Arc::new(MockTransport { body }),
        scene,
    )
    .unwrap()
}

fn order_request() -> PaymentOrderRequest {
    PaymentOrderRequest {
        out_trade_no: "trade-1".into(),
        amount_minor: 199,
        currency: "CNY".into(),
        description: "Order".into(),
        payer_id: None,
        client_context: ClientContext {
            client_type: ClientType::Web,
            client_ip: Some("127.0.0.1".into()),
            return_url: None,
        },
        return_url: None,
        timeout_minutes: Some(30),
        expires_at_unix: None,
    }
}

#[tokio::test]
async fn page_and_wap_return_signed_redirect_urls() {
    for scene in [PaymentScene::AlipayPage, PaymentScene::AlipayWap] {
        let result = adapter(scene, "unused", "{}")
            .create_order(&fixture_context(scene), &order_request())
            .await
            .unwrap();
        match result.action {
            PaymentAction::RedirectUrl { url } => {
                let parsed = url::Url::parse(&url).unwrap();
                let params: BTreeMap<_, _> = parsed.query_pairs().into_owned().collect();
                assert!(params["method"].starts_with("alipay.trade."));
                assert!(!params["sign"].is_empty());
                let biz: serde_json::Value = serde_json::from_str(&params["biz_content"]).unwrap();
                assert_eq!(biz["total_amount"], "1.99");
                assert_eq!(biz["timeout_express"], "30m");
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }
}

#[tokio::test]
async fn sandbox_credentials_select_the_sandbox_gateway() {
    let adapter = AlipayAdapter::from_credentials(
        AlipayCredentials {
            app_id: "ali-app".into(),
            merchant_id: "seller-1".into(),
            private_key: keys().private_b64.clone(),
            alipay_public_keys: vec![keys().public_b64.clone()],
            app_cert_sn: None,
            root_cert_sn: None,
            gateway_url: String::new(),
            notify_url: "https://example.com/webhooks/payment/alipay/binding-public-1".into(),
            sandbox: true,
        },
        Arc::new(MockTransport { body: Vec::new() }),
        PaymentScene::AlipayPage,
    )
    .unwrap();
    let result = adapter
        .create_order(&fixture_context(PaymentScene::AlipayPage), &order_request())
        .await
        .unwrap();
    let PaymentAction::RedirectUrl { url } = result.action else {
        panic!("expected redirect");
    };
    assert_eq!(
        url::Url::parse(&url).unwrap().host_str(),
        Some("openapi-sandbox.dl.alipaydev.com")
    );
}

#[tokio::test]
async fn app_payment_returns_order_string() {
    let result = adapter(PaymentScene::AlipayApp, "unused", "{}")
        .create_order(&fixture_context(PaymentScene::AlipayApp), &order_request())
        .await
        .unwrap();
    match result.action {
        PaymentAction::AppOrder { order } => {
            assert!(order.contains("alipay.trade.app.pay"));
            assert!(order.contains("sign="));
            assert!(
                !order.starts_with("http"),
                "the Alipay APP SDK expects an order string, not a gateway URL"
            );
        }
        other => panic!("unexpected action: {other:?}"),
    }
}

#[tokio::test]
async fn mini_program_returns_provider_trade_number() {
    let result = adapter(
        PaymentScene::AlipayMiniProgram,
        "alipay_trade_create_response",
        r#"{"code":"10000","trade_no":"ali-trade-1"}"#,
    )
    .create_order(
        &fixture_context(PaymentScene::AlipayMiniProgram),
        &order_request(),
    )
    .await
    .unwrap();
    assert_eq!(
        result.action,
        PaymentAction::MiniProgramTradeNo {
            trade_no: "ali-trade-1".into()
        }
    );
}

#[tokio::test]
async fn query_maps_success_amount_and_status() {
    let result = adapter(
        PaymentScene::AlipayPage,
        "alipay_trade_query_response",
        r#"{"code":"10000","trade_no":"ali-trade-1","out_trade_no":"trade-1","trade_status":"TRADE_SUCCESS","total_amount":"1.99"}"#,
    )
    .query_order(
        &fixture_context(PaymentScene::AlipayPage),
        &PaymentQuery {
            out_trade_no: Some("trade-1".into()),
            provider_trade_no: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(result.status, forge_module_payment_api::PaymentStatus::Paid);
    assert_eq!(result.amount_minor, Some(199));
}

#[tokio::test]
async fn trade_not_exist_query_maps_to_order_not_found() {
    let err = adapter(
        PaymentScene::AlipayPage,
        "alipay_trade_query_response",
        r#"{"code":"40004","sub_code":"ACQ.TRADE_NOT_EXIST","msg":"Business Failed"}"#,
    )
    .query_order(
        &fixture_context(PaymentScene::AlipayPage),
        &PaymentQuery {
            out_trade_no: Some("trade-1".into()),
            provider_trade_no: None,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_ORDER_NOT_FOUND");
}

#[tokio::test]
async fn close_maps_success() {
    adapter(
        PaymentScene::AlipayPage,
        "alipay_trade_close_response",
        r#"{"code":"10000"}"#,
    )
    .close_order(
        &fixture_context(PaymentScene::AlipayPage),
        &PaymentClose {
            out_trade_no: "trade-1".into(),
        },
    )
    .await
    .unwrap();
}

fn notification_body(app_id: &str, seller_id: &str, status: &str) -> Vec<u8> {
    let mut params = BTreeMap::from([
        ("app_id".to_string(), app_id.to_string()),
        ("seller_id".to_string(), seller_id.to_string()),
        ("out_trade_no".to_string(), "trade-1".to_string()),
        ("trade_no".to_string(), "ali-trade-1".to_string()),
        ("trade_status".to_string(), status.to_string()),
        ("total_amount".to_string(), "1.99".to_string()),
        ("notify_id".to_string(), "notify-1".to_string()),
        ("sign_type".to_string(), "RSA2".to_string()),
    ]);
    let source = params
        .iter()
        .filter(|(key, value)| key.as_str() != "sign_type" && !value.is_empty())
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&");
    let digest = Sha256::digest(source.as_bytes());
    let signature = keys()
        .private
        .sign(Pkcs1v15Sign::new::<Sha256>(), &digest)
        .unwrap();
    params.insert(
        "sign".into(),
        base64::engine::general_purpose::STANDARD.encode(signature),
    );
    serde_urlencoded::to_string(params).unwrap().into_bytes()
}

fn raw_notification(body: Vec<u8>) -> RawNotification {
    RawNotification {
        headers: Vec::new(),
        query: BTreeMap::new(),
        body,
        received_at_unix: 1,
    }
}

#[tokio::test]
async fn valid_notification_is_verified_and_normalized() {
    let verified = PaymentNotificationVerifier::verify_notification(
        &adapter(PaymentScene::AlipayPage, "unused", "{}"),
        &fixture_notification_context(),
        raw_notification(notification_body("ali-app", "seller-1", "TRADE_SUCCESS")),
    )
    .await
    .unwrap();
    assert_eq!(verified.provider_event_id, "notify-1");
    assert_eq!(verified.amount_minor, 199);
    assert_eq!(verified.out_trade_no, "trade-1");
}

#[tokio::test]
async fn wrong_seller_is_rejected_even_with_valid_signature() {
    let err = PaymentNotificationVerifier::verify_notification(
        &adapter(PaymentScene::AlipayPage, "unused", "{}"),
        &fixture_notification_context(),
        raw_notification(notification_body("ali-app", "seller-2", "TRADE_SUCCESS")),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_MERCHANT_MISMATCH");
}

#[tokio::test]
async fn closed_trade_is_not_success() {
    let verified = PaymentNotificationVerifier::verify_notification(
        &adapter(PaymentScene::AlipayPage, "unused", "{}"),
        &fixture_notification_context(),
        raw_notification(notification_body("ali-app", "seller-1", "TRADE_CLOSED")),
    )
    .await
    .unwrap();
    assert!(!verified.succeeded);
    assert_eq!(verified.trade_state, "TRADE_CLOSED");
}

#[tokio::test]
async fn non_cny_currency_is_rejected_before_network() {
    let adapter = adapter(PaymentScene::AlipayPage, "unused", "{}");
    let mut request = order_request();
    request.currency = "USD".into();

    let err = adapter
        .create_order(&fixture_context(PaymentScene::AlipayPage), &request)
        .await
        .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_INVALID_REQUEST");
}

#[tokio::test]
async fn page_redirect_carries_the_allowlisted_return_url() {
    let mut request = order_request();
    request.return_url = Some("https://shop.example/return".into());
    let result = adapter(PaymentScene::AlipayPage, "unused", "{}")
        .create_order(&fixture_context(PaymentScene::AlipayPage), &request)
        .await
        .unwrap();

    let PaymentAction::RedirectUrl { url } = result.action else {
        panic!("expected redirect");
    };
    let parsed = url::Url::parse(&url).unwrap();
    let params: BTreeMap<_, _> = parsed.query_pairs().into_owned().collect();
    assert_eq!(params["return_url"], "https://shop.example/return");
}
