use forge_module_integrations_api::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
    MerchantCredentialId, ProviderKey,
};
use forge_module_payment_api::{PaymentAdapter, PaymentContext, PaymentQuery, PaymentScene};
use forge_payment_alipay::{AlipayAdapter, AlipayCredentials, ReqwestAlipayTransport};
use std::sync::Arc;

fn required(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_PAYMENT_LIVE=1 and Alipay sandbox credentials"]
async fn live_alipay_query_uses_configured_gateway() {
    assert_eq!(
        std::env::var("FORGE_PAYMENT_LIVE").as_deref(),
        Ok("1"),
        "set FORGE_PAYMENT_LIVE=1 to run live provider tests"
    );
    let app_id = required("FORGE_ALIPAY_PAY_TEST_APP_ID").expect("test AppID");
    let seller_id = required("FORGE_ALIPAY_PAY_TEST_SELLER_ID").expect("test seller ID");
    let private_key = required("FORGE_ALIPAY_PAY_TEST_PRIVATE_KEY").expect("test private key");
    let public_key = required("FORGE_ALIPAY_PAY_TEST_PUBLIC_KEY").expect("test public key");
    let gateway_url = required("FORGE_ALIPAY_PAY_TEST_GATEWAY")
        .unwrap_or_else(|| "https://openapi-sandbox.dl.alipaydev.com/gateway.do".into());
    let out_trade_no = required("FORGE_ALIPAY_PAY_TEST_OUT_TRADE_NO").expect("test order number");
    let adapter = AlipayAdapter::from_credentials(
        AlipayCredentials {
            app_id: app_id.clone(),
            merchant_id: seller_id.clone(),
            private_key,
            alipay_public_keys: vec![public_key],
            app_cert_sn: None,
            root_cert_sn: None,
            gateway_url,
            notify_url: "https://example.invalid/payment/notify".into(),
            sandbox: true,
        },
        Arc::new(ReqwestAlipayTransport::new().expect("build transport")),
        PaymentScene::AlipayPage,
    )
    .expect("build live Alipay adapter");
    let context = PaymentContext {
        tenant_id: "live-test".into(),
        tenant_product_id: None,
        binding_id: "live-binding".into(),
        binding_public_id: "live-public".into(),
        provider: ProviderKey::alipay(),
        scene: PaymentScene::AlipayPage,
        application: IntegrationApplication {
            id: ApplicationId::new("live-app"),
            tenant_id: "live-test".into(),
            connection_id: "live-app".into(),
            provider: ProviderKey::alipay(),
            app_type: IntegrationApplicationType::AlipayApplication,
            app_id,
            display_name: "Live test application".into(),
            enabled: true,
            config_version: 1,
        },
        merchant: MerchantCredential {
            id: MerchantCredentialId::new("live-merchant"),
            tenant_id: "live-test".into(),
            connection_id: "live-merchant".into(),
            provider: ProviderKey::alipay(),
            merchant_id: seller_id,
            display_name: "Live test seller".into(),
            enabled: true,
            config_version: 1,
        },
        merchant_key_version_id: "live:1".into(),
        config_version: 1,
        trust_keys: Vec::new(),
    };
    let result = adapter
        .query_order(
            &context,
            &PaymentQuery {
                out_trade_no: Some(out_trade_no),
                provider_trade_no: None,
            },
        )
        .await
        .expect("live Alipay query");
    assert!(!result.trade_state.is_empty());
}
