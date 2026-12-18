//! WeChat Pay provider factory (feature `payment-wechat`).

use crate::wiring::payment_support as support;
use forge_module_integrations::ConnectionScope;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    NotificationContext, PaymentAdapter, PaymentError, PaymentFuture, PaymentNotificationVerifier,
    PaymentProviderFactory, PaymentProviderRuntime, PaymentRefundNotificationVerifier,
    PaymentScene,
};
use std::sync::Arc;

struct HostWechatPaymentFactory {
    vault: Arc<dyn forge_module_integrations::ConnectionStore>,
    public_url: Option<String>,
}

pub fn factory(
    vault: Arc<dyn forge_module_integrations::ConnectionStore>,
    public_url: Option<String>,
) -> Arc<dyn PaymentProviderFactory> {
    Arc::new(HostWechatPaymentFactory { vault, public_url })
}

#[async_trait::async_trait]
impl PaymentProviderFactory for HostWechatPaymentFactory {
    fn provider(&self) -> ProviderKey {
        ProviderKey::wechat()
    }

    fn build<'a>(
        &'a self,
        context: &'a NotificationContext,
        scenes: &'a [PaymentScene],
    ) -> PaymentFuture<'a, PaymentProviderRuntime> {
        Box::pin(async move {
            let scope = ConnectionScope::for_scope_columns(
                Some(context.tenant_id.as_str()),
                context.tenant_product_id.as_deref(),
            )
            .map_err(PaymentError::PaymentConfigInvalid)?;
            for scene in scenes {
                if !matches!(
                    scene,
                    PaymentScene::WechatNative
                        | PaymentScene::WechatJsapi
                        | PaymentScene::WechatMiniProgram
                        | PaymentScene::WechatApp
                        | PaymentScene::WechatH5
                ) {
                    return Err(PaymentError::UnsupportedScene(scene.as_str().into()));
                }
            }
            let public_url = self.public_url.as_deref().ok_or_else(|| {
                PaymentError::PaymentConfigInvalid(
                    "FORGE_PUBLIC_URL is required for WeChat callbacks".into(),
                )
            })?;
            let private_key = support::secret(
                &self.vault,
                &scope,
                &context.merchant.connection_id,
                "private_key",
            )
            .await?
            .into_bytes();
            let cert_serial = support::secret(
                &self.vault,
                &scope,
                &context.merchant.connection_id,
                "cert_serial",
            )
            .await?;
            let api_v3_key = support::secret(
                &self.vault,
                &scope,
                &context.merchant.connection_id,
                "api_v3_key",
            )
            .await?;
            let mut platform_certificates = Vec::new();
            let mut platform_public_keys = Vec::new();
            for key in &context.trust_keys {
                if key.provider != context.provider
                    || !key.is_active_at(support::now_unix())
                    || !support::trust_key_matches(key, context)
                {
                    continue;
                }
                let (connection_id, field) = support::secret_ref(&key.secret_ref)?;
                let raw = support::secret(&self.vault, &scope, connection_id, field).await?;
                let material = decode_trust_material(raw);
                if field.contains("certificate") || field.contains("cert") {
                    platform_certificates.push(material);
                } else {
                    platform_public_keys.push((key.key_id.clone(), material));
                }
            }
            if platform_certificates.is_empty() && platform_public_keys.is_empty() {
                return Err(PaymentError::PaymentConfigInvalid(
                    "WeChat payment requires a provider trust certificate or public key".into(),
                ));
            }
            let notify_url = format!(
                "{}/webhooks/payment/wechat/{}",
                public_url.trim_end_matches('/'),
                context.binding_public_id
            );
            let refund_notify_url = format!("{notify_url}/refund");
            let credentials = forge_payment_wechat::WechatCredentials {
                app_id: context.application.app_id.clone(),
                merchant_id: context.merchant.merchant_id.clone(),
                api_v3_key,
                private_key_pem: private_key,
                cert_serial,
                notify_url,
                refund_notify_url,
                platform_certificates,
                platform_public_keys,
            };
            let client =
                forge_payment_wechat::WechatNativeAdapter::build_client(&credentials).await?;
            let requested: std::collections::BTreeSet<_> = if scenes.is_empty() {
                [PaymentScene::WechatNative].into_iter().collect()
            } else {
                scenes.iter().copied().collect()
            };
            let mut adapters = Vec::new();
            let mut verifier = None;
            let mut refund_verifier = None;
            for scene in requested {
                let adapter = Arc::new(
                    forge_payment_wechat::WechatNativeAdapter::from_client_for_scene(
                        client.clone(),
                        credentials.notify_url.clone(),
                        credentials.refund_notify_url.clone(),
                        scene,
                    ),
                );
                if verifier.is_none() {
                    verifier = Some(adapter.clone() as Arc<dyn PaymentNotificationVerifier>);
                    refund_verifier =
                        Some(adapter.clone() as Arc<dyn PaymentRefundNotificationVerifier>);
                }
                adapters.push(adapter as Arc<dyn PaymentAdapter>);
            }
            let verifier: Arc<dyn PaymentNotificationVerifier> =
                verifier.expect("at least one WeChat adapter");
            Ok(PaymentProviderRuntime {
                adapters,
                verifier,
                refund_verifier,
            })
        })
    }
}

fn decode_trust_material(raw: String) -> Vec<u8> {
    use base64::Engine;
    if raw.contains("-----BEGIN ") {
        return raw.into_bytes();
    }
    base64::engine::general_purpose::STANDARD
        .decode(raw.as_bytes())
        .unwrap_or_else(|_| raw.into_bytes())
}
