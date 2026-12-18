use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use forge_module_payment_api::{
    ClientContext, ClientType, PaymentAdapter, PaymentContext, PaymentOrderRequest, PaymentScene,
};
use forge_payment_wechat::{WechatCredentials, WechatNativeAdapter};

fn required(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_PAYMENT_LIVE=1 and a dedicated live WeChat merchant"]
async fn live_wechat_native_minimum_payment() {
    assert_eq!(
        std::env::var("FORGE_PAYMENT_LIVE").as_deref(),
        Ok("1"),
        "set FORGE_PAYMENT_LIVE=1 to run live provider tests"
    );
    let app_id = required("FORGE_WECHAT_PAY_TEST_APP_ID").expect("test AppID");
    let merchant_id = required("FORGE_WECHAT_PAY_TEST_MERCHANT_ID").expect("test merchant ID");
    let api_v3_key = required("FORGE_WECHAT_PAY_TEST_API_V3_KEY").expect("test API v3 key");
    let cert_serial = required("FORGE_WECHAT_PAY_TEST_CERT_SERIAL").expect("test cert serial");
    let private_key_path =
        required("FORGE_WECHAT_PAY_TEST_PRIVATE_KEY_FILE").expect("test key file");
    let notify_url = required("FORGE_WECHAT_PAY_TEST_NOTIFY_URL").expect("test notify URL");
    let private_key_pem = std::fs::read(private_key_path).expect("read test private key");
    let refund_notify_url = format!("{}/refund", notify_url.trim_end_matches('/'));
    let credentials = WechatCredentials {
        app_id: app_id.clone(),
        merchant_id: merchant_id.clone(),
        api_v3_key,
        private_key_pem,
        cert_serial,
        notify_url,
        refund_notify_url,
        platform_certificates: Vec::new(),
        platform_public_keys: Vec::new(),
    };
    let adapter = WechatNativeAdapter::new(credentials)
        .await
        .expect("build live WeChat client");
    let context = PaymentContext {
        tenant_id: "live-test".into(),
        tenant_product_id: None,
        binding_id: "live-binding".into(),
        binding_public_id: "live-public".into(),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        application: IntegrationApplication {
            id: ApplicationId::new("live-app"),
            tenant_id: "live-test".into(),
            connection_id: "live-app".into(),
            provider: ProviderKey::wechat(),
            app_type: IntegrationApplicationType::WechatMiniProgram,
            app_id,
            display_name: "Live test application".into(),
            enabled: true,
            config_version: 1,
        },
        merchant: MerchantCredential {
            id: MerchantCredentialId::new("live-merchant"),
            tenant_id: "live-test".into(),
            connection_id: "live-merchant".into(),
            provider: ProviderKey::wechat(),
            merchant_id,
            display_name: "Live test merchant".into(),
            enabled: true,
            config_version: 1,
        },
        merchant_key_version_id: "live:1".into(),
        config_version: 1,
        trust_keys: Vec::new(),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let request = PaymentOrderRequest {
        out_trade_no: format!("forge-live-{now}"),
        amount_minor: 1,
        currency: "CNY".into(),
        description: "Forge live adapter verification".into(),
        payer_id: None,
        client_context: ClientContext {
            client_type: ClientType::Web,
            client_ip: None,
            return_url: None,
        },
        return_url: None,
        timeout_minutes: Some(30),
        expires_at_unix: Some(now + 1_800),
    };
    let result = adapter
        .create_order(&context, &request)
        .await
        .expect("live WeChat create order");
    assert_eq!(result.amount_minor, 1);
    assert_eq!(result.currency, "CNY");
}
