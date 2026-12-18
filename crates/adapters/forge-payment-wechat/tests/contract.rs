use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use async_trait::async_trait;
use base64::Engine;
use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use forge_module_payment_api::{
    ClientContext, ClientType, PaymentAction, PaymentAdapter, PaymentClose, PaymentContext,
    PaymentNotificationVerifier, PaymentOrderRequest, PaymentQuery,
    PaymentRefundNotificationVerifier, PaymentScene, RawNotification, RefundRequest,
};
use forge_payment_wechat::{WechatCredentials, WechatNativeAdapter};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use wxpay_rs::auth::{Signer, Verifier};
use wxpay_rs::http::client::HttpResponse;
use wxpay_rs::http::HttpClient;
use wxpay_rs::utils::timestamp::get_timestamp;
use wxpay_rs::{WxPayClient, WxPayConfig, WxPayError, WxPayResult};

enum MockReply {
    Success(&'static str),
    Timeout,
    ApiError(&'static str),
}

struct MockHttp {
    reply: MockReply,
    requests: AtomicUsize,
    body: Mutex<String>,
}

impl MockHttp {
    fn success(body: &'static str) -> Arc<Self> {
        Arc::new(Self {
            reply: MockReply::Success(body),
            requests: AtomicUsize::new(0),
            body: Mutex::new(String::new()),
        })
    }

    fn timeout() -> Arc<Self> {
        Arc::new(Self {
            reply: MockReply::Timeout,
            requests: AtomicUsize::new(0),
            body: Mutex::new(String::new()),
        })
    }

    fn api_error(code: &'static str) -> Arc<Self> {
        Arc::new(Self {
            reply: MockReply::ApiError(code),
            requests: AtomicUsize::new(0),
            body: Mutex::new(String::new()),
        })
    }

    fn response(&self, body: &str) -> HttpResponse {
        let timestamp = get_timestamp().to_string();
        HttpResponse::new(
            200,
            vec![
                ("Request-ID".into(), "req-1".into()),
                ("Wechatpay-Timestamp".into(), timestamp),
                ("Wechatpay-Nonce".into(), "nonce-1".into()),
                ("Wechatpay-Serial".into(), "PUB_KEY_ID_TEST".into()),
                (
                    "Wechatpay-Signature".into(),
                    "ignored-by-test-verifier".into(),
                ),
                (
                    "Wechatpay-Signature-Type".into(),
                    "WECHATPAY2-SHA256-RSA2048".into(),
                ),
            ],
            body.to_string(),
        )
    }

    fn complete(&self, body: &str) -> WxPayResult<HttpResponse> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        *self.body.lock().unwrap() = body.to_string();
        match &self.reply {
            MockReply::Success(body) => Ok(self.response(body)),
            MockReply::Timeout => Err(WxPayError::Timeout),
            MockReply::ApiError(code) => Err(WxPayError::ApiError {
                code: (*code).into(),
                message: "not found".into(),
            }),
        }
    }
}

#[async_trait]
impl HttpClient for MockHttp {
    async fn get(&self, _url: &str, _headers: Vec<(String, String)>) -> WxPayResult<HttpResponse> {
        self.complete("")
    }

    async fn post(
        &self,
        _url: &str,
        _headers: Vec<(String, String)>,
        body: &str,
    ) -> WxPayResult<HttpResponse> {
        self.complete(body)
    }

    async fn put(
        &self,
        _url: &str,
        _headers: Vec<(String, String)>,
        body: &str,
    ) -> WxPayResult<HttpResponse> {
        self.complete(body)
    }

    async fn delete(
        &self,
        _url: &str,
        _headers: Vec<(String, String)>,
    ) -> WxPayResult<HttpResponse> {
        self.complete("")
    }

    async fn patch(
        &self,
        _url: &str,
        _headers: Vec<(String, String)>,
        body: &str,
    ) -> WxPayResult<HttpResponse> {
        self.complete(body)
    }
}

struct FakeSigner;

#[async_trait]
impl Signer for FakeSigner {
    async fn sign(&self, _message: &str) -> WxPayResult<String> {
        Ok("dGVzdC1zaWduYXR1cmU=".into())
    }

    fn merchant_id(&self) -> &str {
        "mch-1"
    }

    fn cert_serial_number(&self) -> &str {
        "CERT-1"
    }
}

struct AcceptVerifier;

#[async_trait]
impl Verifier for AcceptVerifier {
    async fn verify(&self, _message: &str, _signature: &str) -> WxPayResult<bool> {
        Ok(true)
    }

    async fn verify_with_serial(
        &self,
        _message: &str,
        _signature: &str,
        _serial_number: &str,
    ) -> WxPayResult<bool> {
        Ok(true)
    }
}

async fn adapter(http: Arc<MockHttp>) -> WechatNativeAdapter {
    adapter_with_verifier(http, AcceptVerifier).await
}

async fn adapter_with_verifier<V>(http: Arc<MockHttp>, verifier: V) -> WechatNativeAdapter
where
    V: Verifier + 'static,
{
    adapter_with_verifier_and_scene(http, verifier, PaymentScene::WechatNative).await
}

async fn adapter_with_verifier_and_scene<V>(
    http: Arc<MockHttp>,
    verifier: V,
    scene: PaymentScene,
) -> WechatNativeAdapter
where
    V: Verifier + 'static,
{
    let config = WxPayConfig::builder()
        .app_id("wx-app")
        .merchant_id("mch-1")
        .api_v3_key("0123456789abcdef0123456789abcdef")
        .private_key(vec![1])
        .cert_serial_number("CERT-1")
        .build()
        .unwrap();
    let client = WxPayClient::builder()
        .config(config)
        .http_client(MockHttpClient(http))
        .signer(FakeSigner)
        .verifier(verifier)
        .build()
        .await
        .unwrap();
    WechatNativeAdapter::from_client_for_scene(
        Arc::new(client),
        "https://example.com/webhooks/payment/wechat/binding-public",
        "https://example.com/webhooks/payment/wechat/binding-public/refund",
        scene,
    )
}

async fn adapter_for_scene(http: Arc<MockHttp>, scene: PaymentScene) -> WechatNativeAdapter {
    adapter_with_verifier_and_scene(http, AcceptVerifier, scene).await
}

struct ExactNotificationVerifier {
    message: String,
    serial: String,
}

#[async_trait]
impl Verifier for ExactNotificationVerifier {
    async fn verify(&self, _message: &str, _signature: &str) -> WxPayResult<bool> {
        Ok(false)
    }

    async fn verify_with_serial(
        &self,
        message: &str,
        signature: &str,
        serial: &str,
    ) -> WxPayResult<bool> {
        Ok(message == self.message && signature == "signature" && serial == self.serial)
    }
}

struct UnknownNotificationKey;

#[async_trait]
impl Verifier for UnknownNotificationKey {
    async fn verify(&self, _message: &str, _signature: &str) -> WxPayResult<bool> {
        Ok(false)
    }

    async fn verify_with_serial(
        &self,
        _message: &str,
        _signature: &str,
        serial: &str,
    ) -> WxPayResult<bool> {
        Err(WxPayError::CertificateNotFound(serial.into()))
    }
}

struct MockHttpClient(Arc<MockHttp>);

#[async_trait]
impl HttpClient for MockHttpClient {
    async fn get(&self, url: &str, headers: Vec<(String, String)>) -> WxPayResult<HttpResponse> {
        self.0.get(url, headers).await
    }

    async fn post(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        body: &str,
    ) -> WxPayResult<HttpResponse> {
        self.0.post(url, headers, body).await
    }

    async fn put(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        body: &str,
    ) -> WxPayResult<HttpResponse> {
        self.0.put(url, headers, body).await
    }

    async fn delete(&self, url: &str, headers: Vec<(String, String)>) -> WxPayResult<HttpResponse> {
        self.0.delete(url, headers).await
    }

    async fn patch(
        &self,
        url: &str,
        headers: Vec<(String, String)>,
        body: &str,
    ) -> WxPayResult<HttpResponse> {
        self.0.patch(url, headers, body).await
    }
}

fn fixture_context(scene: PaymentScene) -> PaymentContext {
    PaymentContext {
        tenant_id: "acme".into(),
        tenant_product_id: None,
        binding_id: "binding-1".into(),
        binding_public_id: "binding-public".into(),
        provider: ProviderKey::wechat(),
        scene,
        application: IntegrationApplication {
            id: ApplicationId::new("app-1"),
            tenant_id: "acme".into(),
            connection_id: "conn-app".into(),
            provider: ProviderKey::wechat(),
            app_type: IntegrationApplicationType::WechatMiniProgram,
            app_id: "wx-app".into(),
            display_name: "Application".into(),
            enabled: true,
            config_version: 1,
        },
        merchant: MerchantCredential {
            id: MerchantCredentialId::new("merchant-1"),
            tenant_id: "acme".into(),
            connection_id: "conn-merchant".into(),
            provider: ProviderKey::wechat(),
            merchant_id: "mch-1".into(),
            display_name: "Merchant".into(),
            enabled: true,
            config_version: 1,
        },
        merchant_key_version_id: "merchant-1:1".into(),
        config_version: 1,
        trust_keys: Vec::new(),
    }
}

fn order_request(amount_minor: i64) -> PaymentOrderRequest {
    PaymentOrderRequest {
        out_trade_no: "trade-1".into(),
        amount_minor,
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
        expires_at_unix: Some(1_900),
    }
}

fn notification(
    appid: &str,
    merchant_id: &str,
    total: u64,
    timestamp: i64,
) -> (RawNotification, String) {
    let key = "0123456789abcdef0123456789abcdef";
    let cipher = Aes256Gcm::new_from_slice(key.as_bytes()).unwrap();
    let nonce = b"nonce1234567";
    let plaintext = serde_json::json!({
        "appid": appid,
        "mchid": merchant_id,
        "out_trade_no": "trade-1",
        "transaction_id": "wx-trade-1",
        "trade_type": "NATIVE",
        "trade_state": "SUCCESS",
        "trade_state_desc": "success",
        "bank_type": "OTHERS",
        "success_time": "2026-12-10T10:00:00+08:00",
        "amount": {"total": total, "currency": "CNY"}
    })
    .to_string();
    let ciphertext = cipher
        .encrypt(
            &Nonce::from(*nonce),
            Payload {
                msg: plaintext.as_bytes(),
                aad: b"transaction",
            },
        )
        .unwrap();
    let body = serde_json::json!({
        "id": "EV-1",
        "create_time": "2026-12-10T10:00:00+08:00",
        "event_type": "TRANSACTION.SUCCESS",
        "resource": {
            "algorithm": "AEAD_AES_256_GCM",
            "ciphertext": base64::engine::general_purpose::STANDARD.encode(ciphertext),
            "associated_data": "transaction",
            "nonce": "nonce1234567"
        }
    })
    .to_string();
    (
        RawNotification {
            headers: vec![
                ("wechatpay-timestamp".into(), timestamp.to_string()),
                ("wechatpay-nonce".into(), "signature-nonce".into()),
                ("wechatpay-serial".into(), "PUB_KEY_ID_1".into()),
                ("wechatpay-signature".into(), "signature".into()),
            ],
            query: Default::default(),
            body: body.as_bytes().to_vec(),
            received_at_unix: timestamp.max(0) as u64,
        },
        body,
    )
}

#[tokio::test]
async fn native_create_maps_code_url_and_signed_server_request() {
    let http = MockHttp::success(r#"{"code_url":"weixin://wxpay/native"}"#);
    let adapter = adapter(http.clone()).await;
    let result = adapter
        .create_order(
            &fixture_context(PaymentScene::WechatNative),
            &order_request(199),
        )
        .await
        .unwrap();

    assert_eq!(
        result.action,
        PaymentAction::QrCodeUrl {
            url: "weixin://wxpay/native".into()
        }
    );
    assert_eq!(result.amount_minor, 199);
    let body: serde_json::Value = serde_json::from_str(&http.body.lock().unwrap()).unwrap();
    assert_eq!(body["appid"], "wx-app");
    assert_eq!(body["mchid"], "mch-1");
    assert_eq!(body["amount"]["total"], 199);
    assert_eq!(
        body["notify_url"],
        "https://example.com/webhooks/payment/wechat/binding-public"
    );
    assert_eq!(body["time_expire"], "1970-01-01T00:31:40Z");
}

#[tokio::test]
async fn native_query_maps_success() {
    let http = MockHttp::success(
        r#"{
            "appid":"wx-app",
            "mchid":"mch-1",
            "out_trade_no":"trade-1",
            "transaction_id":"wx-trade-1",
            "trade_state":"SUCCESS",
            "amount":{"total":199,"currency":"CNY"}
        }"#,
    );
    let adapter = adapter(http).await;
    let result = adapter
        .query_order(
            &fixture_context(PaymentScene::WechatNative),
            &PaymentQuery {
                out_trade_no: Some("trade-1".into()),
                provider_trade_no: None,
            },
        )
        .await
        .unwrap();

    assert_eq!(result.status, forge_module_payment_api::PaymentStatus::Paid);
    assert_eq!(result.amount_minor, Some(199));
    assert_eq!(result.provider_trade_no.as_deref(), Some("wx-trade-1"));
}

#[tokio::test]
async fn unsupported_scene_is_rejected_before_network() {
    let http = MockHttp::success("{}");
    let adapter = adapter(http.clone()).await;
    let err = adapter
        .create_order(
            &fixture_context(PaymentScene::AlipayPage),
            &order_request(199),
        )
        .await
        .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_UNSUPPORTED_SCENE");
    assert_eq!(http.requests.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn transport_timeout_remains_unknown() {
    let http = MockHttp::timeout();
    let adapter = adapter(http).await;
    let err = adapter
        .create_order(
            &fixture_context(PaymentScene::WechatNative),
            &order_request(199),
        )
        .await
        .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_TIMEOUT_UNKNOWN");
}

#[tokio::test]
async fn close_maps_to_one_normalized_result() {
    let http = MockHttp::success("");
    let adapter = adapter(http).await;
    adapter
        .close_order(
            &fixture_context(PaymentScene::WechatNative),
            &PaymentClose {
                out_trade_no: "trade-1".into(),
            },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn app_payment_returns_signed_client_parameters() {
    let http = MockHttp::success(r#"{"prepay_id":"wx-prepay-app"}"#);
    let adapter = adapter_for_scene(http, PaymentScene::WechatApp).await;
    let result = adapter
        .create_order(
            &fixture_context(PaymentScene::WechatApp),
            &order_request(199),
        )
        .await
        .unwrap();
    match result.action {
        PaymentAction::App { params } => {
            assert_eq!(params.app_id, "wx-app");
            assert_eq!(params.partner_id, "mch-1");
            assert_eq!(params.prepay_id, "wx-prepay-app");
            assert_eq!(params.package, "Sign=WXPay");
        }
        other => panic!("unexpected action: {other:?}"),
    }
}

#[tokio::test]
async fn h5_payment_requires_client_ip_and_returns_redirect() {
    let http = MockHttp::success(
        r#"{"h5_url":"https://wx.tenpay.com/cgi-bin/mmpayweb-bin/checkmweb?prepay_id=x"}"#,
    );
    let adapter = adapter_for_scene(http, PaymentScene::WechatH5).await;
    let mut request = order_request(199);
    request.client_context.client_ip = None;
    let err = adapter
        .create_order(&fixture_context(PaymentScene::WechatH5), &request)
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_INVALID_REQUEST");
}

#[tokio::test]
async fn h5_payment_maps_redirect_when_ip_is_present() {
    let http = MockHttp::success(
        r#"{"h5_url":"https://wx.tenpay.com/cgi-bin/mmpayweb-bin/checkmweb?prepay_id=x"}"#,
    );
    let adapter = adapter_for_scene(http, PaymentScene::WechatH5).await;
    let result = adapter
        .create_order(
            &fixture_context(PaymentScene::WechatH5),
            &order_request(199),
        )
        .await
        .unwrap();
    assert!(matches!(result.action, PaymentAction::RedirectUrl { .. }));
}

#[tokio::test]
async fn jsapi_and_mini_program_require_linked_openid() {
    for scene in [PaymentScene::WechatJsapi, PaymentScene::WechatMiniProgram] {
        let http = MockHttp::success(r#"{"prepay_id":"wx-prepay-jsapi"}"#);
        let adapter = adapter_for_scene(http, scene).await;
        let mut request = order_request(199);
        request.payer_id = Some("openid-1".into());
        let result = adapter
            .create_order(&fixture_context(scene), &request)
            .await
            .unwrap();
        match result.action {
            PaymentAction::Jsapi { params } => {
                assert_eq!(params.app_id, "wx-app");
                assert_eq!(params.package, "prepay_id=wx-prepay-jsapi");
                assert_eq!(params.sign_type, "RSA");
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }
}

#[test]
fn credentials_debug_redacts_secret_material() {
    let credentials = WechatCredentials {
        app_id: "wx-app".into(),
        merchant_id: "mch-1".into(),
        api_v3_key: "secret-api-key".into(),
        private_key_pem: b"secret-private-key".to_vec(),
        cert_serial: "CERT-1".into(),
        notify_url: "https://example.com/notify".into(),
        refund_notify_url: "https://example.com/notify/refund".into(),
        platform_certificates: vec![b"certificate".to_vec()],
        platform_public_keys: vec![("key-1".into(), b"public-key".to_vec())],
    };
    let debug = format!("{credentials:?}");
    assert!(!debug.contains("secret-api-key"));
    assert!(!debug.contains("secret-private-key"));
    assert!(!debug.contains("public-key"));
}

#[tokio::test]
async fn raw_body_signature_and_decryption_produce_normalized_notification() {
    let timestamp = get_timestamp();
    let (raw, body) = notification("wx-app", "mch-1", 199, timestamp);
    let message = format!("{timestamp}\nsignature-nonce\n{body}\n");
    let adapter = adapter_with_verifier(
        MockHttp::success("{}"),
        ExactNotificationVerifier {
            message,
            serial: "PUB_KEY_ID_1".into(),
        },
    )
    .await;
    let verified = PaymentNotificationVerifier::verify_notification(
        &adapter,
        &fixture_context(PaymentScene::WechatNative).notification_context(),
        raw,
    )
    .await
    .unwrap();

    assert_eq!(verified.provider_event_id, "EV-1");
    assert_eq!(verified.out_trade_no, "trade-1");
    assert_eq!(verified.amount_minor, 199);
    assert_eq!(verified.currency, "CNY");
    assert!(verified.succeeded);
}

#[tokio::test]
async fn unknown_platform_key_is_a_signature_failure() {
    let timestamp = get_timestamp();
    let (raw, _) = notification("wx-app", "mch-1", 199, timestamp);
    let adapter = adapter_with_verifier(MockHttp::success("{}"), UnknownNotificationKey).await;
    let err = PaymentNotificationVerifier::verify_notification(
        &adapter,
        &fixture_context(PaymentScene::WechatNative).notification_context(),
        raw,
    )
    .await
    .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_SIGNATURE_INVALID");
}

#[tokio::test]
async fn valid_signature_for_wrong_application_is_rejected() {
    let timestamp = get_timestamp();
    let (raw, body) = notification("other-app", "mch-1", 199, timestamp);
    let message = format!("{timestamp}\nsignature-nonce\n{body}\n");
    let adapter = adapter_with_verifier(
        MockHttp::success("{}"),
        ExactNotificationVerifier {
            message,
            serial: "PUB_KEY_ID_1".into(),
        },
    )
    .await;
    let err = PaymentNotificationVerifier::verify_notification(
        &adapter,
        &fixture_context(PaymentScene::WechatNative).notification_context(),
        raw,
    )
    .await
    .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_MERCHANT_MISMATCH");
}

#[tokio::test]
async fn stale_callback_is_rejected_before_acceptance() {
    let timestamp = 0;
    let (raw, _) = notification("wx-app", "mch-1", 199, timestamp);
    let adapter = adapter_with_verifier(
        MockHttp::success("{}"),
        ExactNotificationVerifier {
            message: String::new(),
            serial: "PUB_KEY_ID_1".into(),
        },
    )
    .await;
    let err = PaymentNotificationVerifier::verify_notification(
        &adapter,
        &fixture_context(PaymentScene::WechatNative).notification_context(),
        raw,
    )
    .await
    .unwrap_err();

    assert_eq!(err.code(), "PAYMENT_SIGNATURE_INVALID");
}

fn refund_notification(
    mchid: &str,
    refund_status: &str,
    refund: u64,
    total: u64,
    timestamp: i64,
) -> (RawNotification, String) {
    let key = "0123456789abcdef0123456789abcdef";
    let cipher = Aes256Gcm::new_from_slice(key.as_bytes()).unwrap();
    let nonce = b"nonce1234567";
    let plaintext = serde_json::json!({
        "mchid": mchid,
        "out_trade_no": "trade-1",
        "transaction_id": "wx-trade-1",
        "out_refund_no": "refund_1",
        "refund_id": "wx-refund-1",
        "refund_status": refund_status,
        "amount": {
            "total": total,
            "refund": refund,
            "payer_total": total,
            "payer_refund": refund
        }
    })
    .to_string();
    let ciphertext = cipher
        .encrypt(
            &Nonce::from(*nonce),
            Payload {
                msg: plaintext.as_bytes(),
                aad: b"refund",
            },
        )
        .unwrap();
    let body = serde_json::json!({
        "id": "EV-REFUND-1",
        "create_time": "2026-12-10T10:00:00+08:00",
        "event_type": format!("REFUND.{refund_status}"),
        "resource": {
            "algorithm": "AEAD_AES_256_GCM",
            "ciphertext": base64::engine::general_purpose::STANDARD.encode(ciphertext),
            "associated_data": "refund",
            "nonce": "nonce1234567"
        }
    })
    .to_string();
    (
        RawNotification {
            headers: vec![
                ("wechatpay-timestamp".into(), timestamp.to_string()),
                ("wechatpay-nonce".into(), "signature-nonce".into()),
                ("wechatpay-serial".into(), "PUB_KEY_ID_1".into()),
                ("wechatpay-signature".into(), "signature".into()),
            ],
            query: Default::default(),
            body: body.as_bytes().to_vec(),
            received_at_unix: timestamp.max(0) as u64,
        },
        body,
    )
}

#[tokio::test]
async fn refund_notification_is_verified_and_normalized() {
    let timestamp = get_timestamp();
    let (raw, body) = refund_notification("mch-1", "SUCCESS", 100, 100, timestamp);
    let message = format!("{timestamp}\nsignature-nonce\n{body}\n");
    let adapter = adapter_with_verifier(
        MockHttp::success("{}"),
        ExactNotificationVerifier {
            message,
            serial: "PUB_KEY_ID_1".into(),
        },
    )
    .await;
    let verified = PaymentRefundNotificationVerifier::verify_refund_notification(
        &adapter,
        &fixture_context(PaymentScene::WechatNative).notification_context(),
        raw,
    )
    .await
    .unwrap();
    assert_eq!(verified.out_refund_no, "refund_1");
    assert_eq!(verified.refund_status, "SUCCESS");
    assert_eq!(verified.amount_minor, 100);
    assert_eq!(verified.total_amount_minor, 100);
}

#[tokio::test]
async fn refund_notification_with_inconsistent_amount_is_rejected() {
    let timestamp = get_timestamp();
    let (raw, body) = refund_notification("mch-1", "SUCCESS", 101, 100, timestamp);
    let message = format!("{timestamp}\nsignature-nonce\n{body}\n");
    let adapter = adapter_with_verifier(
        MockHttp::success("{}"),
        ExactNotificationVerifier {
            message,
            serial: "PUB_KEY_ID_1".into(),
        },
    )
    .await;
    let err = PaymentRefundNotificationVerifier::verify_refund_notification(
        &adapter,
        &fixture_context(PaymentScene::WechatNative).notification_context(),
        raw,
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_PROVIDER_REJECTED");
}

#[tokio::test]
async fn create_refund_includes_refund_notify_url() {
    let http = MockHttp::success(
        r#"{
            "refund_id":"wx-refund-1",
            "out_refund_no":"refund_1",
            "transaction_id":"wx-trade-1",
            "out_trade_no":"trade-1",
            "channel":"ORIGINAL",
            "user_received_account":"支付用户零钱",
            "success_time":null,
            "create_time":"2026-12-10T10:00:00+08:00",
            "status":"PROCESSING",
            "amount":{"total":199,"refund":100,"payer_total":199,"payer_refund":100,"currency":"CNY"}
        }"#,
    );
    let adapter = adapter(http.clone()).await;
    adapter
        .create_refund(
            &fixture_context(PaymentScene::WechatNative),
            &RefundRequest {
                out_trade_no: "trade-1".into(),
                out_refund_no: "refund_1".into(),
                amount_minor: 100,
                original_amount_minor: 199,
                currency: "CNY".into(),
                reason: None,
            },
        )
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_str(&http.body.lock().unwrap()).unwrap();
    assert_eq!(
        body["notify_url"],
        "https://example.com/webhooks/payment/wechat/binding-public/refund"
    );
}

#[tokio::test]
async fn order_not_exist_query_maps_to_order_not_found() {
    let http = MockHttp::api_error("ORDER_NOT_EXIST");
    let adapter = adapter(http).await;
    let err = adapter
        .query_order(
            &fixture_context(PaymentScene::WechatNative),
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
async fn pay_error_query_maps_to_failed() {
    let http = MockHttp::success(
        r#"{
            "appid":"wx-app",
            "mchid":"mch-1",
            "out_trade_no":"trade-1",
            "transaction_id":"wx-trade-1",
            "trade_state":"PAYERROR",
            "amount":{"total":199,"currency":"CNY"}
        }"#,
    );
    let adapter = adapter(http).await;
    let result = adapter
        .query_order(
            &fixture_context(PaymentScene::WechatNative),
            &PaymentQuery {
                out_trade_no: Some("trade-1".into()),
                provider_trade_no: None,
            },
        )
        .await
        .unwrap();

    assert_eq!(
        result.status,
        forge_module_payment_api::PaymentStatus::Failed
    );
}

#[tokio::test]
async fn non_cny_currency_and_oversized_trade_numbers_are_rejected() {
    let http = MockHttp::success("{}");
    let adapter = adapter(http.clone()).await;

    let mut usd = order_request(199);
    usd.currency = "USD".into();
    let err = adapter
        .create_order(&fixture_context(PaymentScene::WechatNative), &usd)
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_INVALID_REQUEST");

    let mut long = order_request(199);
    long.out_trade_no = "trade_0123456789abcdef0123456789abcdef".into();
    let err = adapter
        .create_order(&fixture_context(PaymentScene::WechatNative), &long)
        .await
        .unwrap_err();
    assert_eq!(err.code(), "PAYMENT_INVALID_REQUEST");
    assert_eq!(http.requests.load(Ordering::SeqCst), 0);
}
