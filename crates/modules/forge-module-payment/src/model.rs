use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    PaymentAction, PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId,
    PaymentNotificationId, PaymentNotificationStatus, PaymentRefundId, PaymentRefundStatus,
    PaymentScene,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentBindingRecord {
    pub id: PaymentBindingId,
    pub public_id: String,
    pub tenant_id: String,
    pub application_id: String,
    pub merchant_credential_id: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentMethodRecord {
    pub id: PaymentMethodId,
    pub tenant_id: String,
    pub binding_id: PaymentBindingId,
    pub provider: ProviderKey,
    pub scene: PaymentScene,
    pub display_name: String,
    pub allowed_return_urls: Vec<String>,
    pub enabled: bool,
    pub config_version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentAttemptRecord {
    pub id: PaymentAttemptId,
    pub tenant_id: String,
    pub method_id: PaymentMethodId,
    pub provider: ProviderKey,
    pub scene: PaymentScene,
    pub binding_id: PaymentBindingId,
    pub application_id: String,
    pub merchant_credential_id: String,
    pub merchant_key_version_id: String,
    pub config_version: u64,
    pub source: String,
    pub payable_id: String,
    pub out_trade_no: String,
    pub amount_minor: i64,
    pub currency: String,
    pub status: PaymentAttemptStatus,
    pub idempotency_key: String,
    pub request_sha256: String,
    pub provider_trade_no: Option<String>,
    pub client_action_json: Option<Value>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub expires_at_unix: Option<u64>,
    pub paid_at_unix: Option<u64>,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
}

impl PaymentAttemptRecord {
    pub fn action(&self) -> Option<PaymentAction> {
        self.client_action_json
            .as_ref()
            .and_then(|value| serde_json::from_value(value.clone()).ok())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentNotificationRecord {
    pub id: PaymentNotificationId,
    pub tenant_id: String,
    pub binding_id: PaymentBindingId,
    pub attempt_id: Option<PaymentAttemptId>,
    pub provider_event_id: String,
    pub event_type: String,
    pub payload_sha256: String,
    pub sanitized_payload_json: Value,
    pub status: PaymentNotificationStatus,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub verified_at_unix: Option<u64>,
    pub processed_at_unix: Option<u64>,
    pub created_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentRefundRecord {
    pub id: PaymentRefundId,
    pub tenant_id: String,
    pub attempt_id: PaymentAttemptId,
    pub out_refund_no: String,
    pub amount_minor: i64,
    pub currency: String,
    pub status: PaymentRefundStatus,
    pub provider_refund_id: Option<String>,
    pub idempotency_key: String,
    pub request_sha256: String,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
}
