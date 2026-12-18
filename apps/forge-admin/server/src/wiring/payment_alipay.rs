//! Alipay provider factory (feature `payment-alipay`).

use crate::wiring::payment_support as support;
use forge_module_integrations::ConnectionScope;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    NotificationContext, PaymentAdapter, PaymentError, PaymentFuture, PaymentNotificationVerifier,
    PaymentProviderFactory, PaymentProviderRuntime, PaymentScene,
};
use std::sync::Arc;

struct HostAlipayPaymentFactory {
    vault: Arc<dyn forge_module_integrations::ConnectionStore>,
    public_url: Option<String>,
}

pub fn factory(
    vault: Arc<dyn forge_module_integrations::ConnectionStore>,
    public_url: Option<String>,
) -> Arc<dyn PaymentProviderFactory> {
    Arc::new(HostAlipayPaymentFactory { vault, public_url })
}

#[async_trait::async_trait]
impl PaymentProviderFactory for HostAlipayPaymentFactory {
    fn provider(&self) -> ProviderKey {
        ProviderKey::alipay()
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
                    PaymentScene::AlipayPage
                        | PaymentScene::AlipayWap
                        | PaymentScene::AlipayApp
                        | PaymentScene::AlipayMiniProgram
                ) {
                    return Err(PaymentError::UnsupportedScene(scene.as_str().into()));
                }
            }
            let public_url = self.public_url.as_deref().ok_or_else(|| {
                PaymentError::PaymentConfigInvalid(
                    "FORGE_PUBLIC_URL is required for Alipay callbacks".into(),
                )
            })?;
            let private_key = support::secret(
                &self.vault,
                &scope,
                &context.merchant.connection_id,
                "private_key",
            )
            .await?;
            let app_cert_sn = support::optional_secret(
                &self.vault,
                &scope,
                &context.merchant.connection_id,
                "app_cert_sn",
            )
            .await?;
            let root_cert_sn = support::optional_secret(
                &self.vault,
                &scope,
                &context.merchant.connection_id,
                "root_cert_sn",
            )
            .await?;
            let sandbox = support::optional_secret(
                &self.vault,
                &scope,
                &context.merchant.connection_id,
                "alipay_sandbox",
            )
            .await?
            .as_deref()
            .is_some_and(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                )
            });
            let gateway_url = support::optional_secret(
                &self.vault,
                &scope,
                &context.merchant.connection_id,
                "alipay_gateway_url",
            )
            .await?
            .unwrap_or_default();
            let mut alipay_public_keys = Vec::new();
            for key in &context.trust_keys {
                if key.provider != context.provider
                    || !key.is_active_at(support::now_unix())
                    || !support::trust_key_matches(key, context)
                {
                    continue;
                }
                let (connection_id, field) = support::secret_ref(&key.secret_ref)?;
                alipay_public_keys
                    .push(support::secret(&self.vault, &scope, connection_id, field).await?);
            }
            if alipay_public_keys.is_empty() {
                return Err(PaymentError::PaymentConfigInvalid(
                    "Alipay requires a trusted Alipay public key".into(),
                ));
            }
            let credentials = forge_payment_alipay::AlipayCredentials {
                app_id: context.application.app_id.clone(),
                merchant_id: context.merchant.merchant_id.clone(),
                private_key,
                alipay_public_keys,
                app_cert_sn,
                root_cert_sn,
                gateway_url,
                notify_url: format!(
                    "{}/webhooks/payment/alipay/{}",
                    public_url.trim_end_matches('/'),
                    context.binding_public_id
                ),
                sandbox,
            };
            let transport: Arc<dyn forge_payment_alipay::AlipayTransport> = Arc::new(
                forge_payment_alipay::ReqwestAlipayTransport::new()
                    .map_err(PaymentError::Internal)?,
            );
            let requested: std::collections::BTreeSet<_> = if scenes.is_empty() {
                [PaymentScene::AlipayPage].into_iter().collect()
            } else {
                scenes.iter().copied().collect()
            };
            let mut adapters = Vec::new();
            let mut verifier = None;
            for scene in requested {
                let adapter = Arc::new(forge_payment_alipay::AlipayAdapter::from_credentials(
                    credentials.clone(),
                    transport.clone(),
                    scene,
                )?);
                if verifier.is_none() {
                    verifier = Some(adapter.clone() as Arc<dyn PaymentNotificationVerifier>);
                }
                adapters.push(adapter as Arc<dyn PaymentAdapter>);
            }
            Ok(PaymentProviderRuntime {
                adapters,
                verifier: verifier.expect("at least one Alipay adapter"),
                refund_verifier: None,
            })
        })
    }
}
