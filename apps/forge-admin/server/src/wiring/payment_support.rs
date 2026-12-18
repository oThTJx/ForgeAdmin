//! Shared helpers for host payment provider factories.

use forge_module_integrations_api::{ProviderTrustKey, TrustKeyScope};
use forge_module_integrations::ConnectionScope;
use forge_module_payment_api::{NotificationContext, PaymentError};
use std::sync::Arc;

pub(crate) fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub(crate) async fn secret(
    vault: &Arc<dyn forge_module_integrations::ConnectionStore>,
    scope: &ConnectionScope,
    connection_id: &str,
    field: &str,
) -> Result<String, PaymentError> {
    vault
        .secret_by_connection(scope, connection_id, field)
        .await
        .map_err(|_| {
            PaymentError::PaymentConfigInvalid(format!(
                "unable to read payment secret field `{field}`"
            ))
        })?
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            PaymentError::PaymentConfigInvalid(format!(
                "payment secret field `{field}` is not configured"
            ))
        })
}

#[cfg(feature = "payment-alipay")]
pub(crate) async fn optional_secret(
    vault: &Arc<dyn forge_module_integrations::ConnectionStore>,
    scope: &ConnectionScope,
    connection_id: &str,
    field: &str,
) -> Result<Option<String>, PaymentError> {
    vault
        .secret_by_connection(scope, connection_id, field)
        .await
        .map_err(|_| {
            PaymentError::PaymentConfigInvalid(format!(
                "unable to read payment secret field `{field}`"
            ))
        })
}

pub(crate) fn secret_ref(secret_ref: &str) -> Result<(&str, &str), PaymentError> {
    let (connection_id, field) = secret_ref.split_once(':').ok_or_else(|| {
        PaymentError::PaymentConfigInvalid(
            "trust key secret_ref must use connection_id:field".into(),
        )
    })?;
    if connection_id.is_empty() || field.is_empty() {
        return Err(PaymentError::PaymentConfigInvalid(
            "trust key secret_ref must use connection_id:field".into(),
        ));
    }
    Ok((connection_id, field))
}

pub(crate) fn trust_key_matches(key: &ProviderTrustKey, context: &NotificationContext) -> bool {
    match key.scope {
        TrustKeyScope::Provider => true,
        TrustKeyScope::Application => {
            key.scope_id.as_deref() == Some(context.application.id.as_str())
        }
        TrustKeyScope::Merchant => key.scope_id.as_deref() == Some(context.merchant.id.as_str()),
    }
}
