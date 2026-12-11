mod memory;
#[cfg(feature = "postgres")]
mod postgres;

pub use memory::MemoryPaymentStore;
#[cfg(feature = "postgres")]
pub use postgres::PgPaymentStore;

use crate::model::{
    PaymentAttemptRecord, PaymentBindingRecord, PaymentMethodRecord, PaymentNotificationRecord,
    PaymentRefundRecord,
};
use forge_events::EventEnvelope;
use forge_module_payment_api::{
    PaymentAction, PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId,
    PaymentNotificationId, PaymentRefundId, PaymentRefundStatus,
};
use serde::{Deserialize, Serialize};

/// Whether this refund still consumes the attempt's refundable amount.
///
/// `Failed` normally means the provider definitively rejected the refund and
/// the amount is free again. An ABNORMAL provider status is different: the
/// provider may still settle it later, so it must keep its reservation until
/// it becomes SUCCESS or CLOSED.
pub(crate) fn refund_reserves_capacity(refund: &PaymentRefundRecord) -> bool {
    match refund.status {
        PaymentRefundStatus::Closed => false,
        PaymentRefundStatus::Failed => {
            refund.failure_code.as_deref() == Some(crate::REFUND_ABNORMAL_FAILURE_CODE)
        }
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentHealth {
    pub pending_over_35m: u64,
    pub unknown_over_15m: u64,
    pub refund_pending_over_30m: u64,
    pub notifications_last_hour: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateAttemptResult {
    Created(PaymentAttemptRecord),
    Existing(PaymentAttemptRecord),
}

impl CreateAttemptResult {
    pub fn into_attempt(self) -> PaymentAttemptRecord {
        match self {
            Self::Created(attempt) | Self::Existing(attempt) => attempt,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateNotificationResult {
    Created(PaymentNotificationRecord),
    Duplicate(PaymentNotificationRecord),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptTransition {
    pub attempt_id: PaymentAttemptId,
    pub expected: PaymentAttemptStatus,
    pub next: PaymentAttemptStatus,
    pub updated_at_unix: u64,
    pub paid_at_unix: Option<u64>,
}

#[async_trait::async_trait]
pub trait PaymentStore: Send + Sync {
    async fn upsert_binding(&self, binding: PaymentBindingRecord) -> Result<(), String>;
    async fn list_bindings(&self, tenant_id: &str) -> Result<Vec<PaymentBindingRecord>, String>;
    async fn list_tenant_ids(&self) -> Result<Vec<String>, String>;
    async fn upsert_method(&self, method: PaymentMethodRecord) -> Result<(), String>;
    async fn get_method(
        &self,
        tenant_id: &str,
        method_id: &PaymentMethodId,
    ) -> Result<Option<PaymentMethodRecord>, String>;
    async fn list_methods(&self, tenant_id: &str) -> Result<Vec<PaymentMethodRecord>, String>;
    async fn get_binding_by_public_id(
        &self,
        public_id: &str,
    ) -> Result<Option<PaymentBindingRecord>, String>;
    async fn get_binding(
        &self,
        tenant_id: &str,
        binding_id: &PaymentBindingId,
    ) -> Result<Option<PaymentBindingRecord>, String>;

    async fn create_attempt(
        &self,
        attempt: PaymentAttemptRecord,
    ) -> Result<CreateAttemptResult, String>;
    async fn get_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<Option<PaymentAttemptRecord>, String>;
    async fn list_attempts(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentAttemptRecord>, u64), String>;
    async fn list_stale_submitting_attempts(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String>;
    /// Non-terminal attempts whose `expires_at` has elapsed (legacy NULL never matches).
    async fn list_expirable_attempts(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String>;
    async fn get_attempt_by_out_trade_no(
        &self,
        tenant_id: &str,
        out_trade_no: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String>;
    async fn get_attempt_by_idempotency(
        &self,
        tenant_id: &str,
        source: &str,
        payable_id: &str,
        idempotency_key: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String>;
    /// Most recent attempt for a payable, regardless of status. Used to enforce
    /// one live attempt per payable and to reject a second charge after payment.
    async fn find_attempt_by_payable(
        &self,
        tenant_id: &str,
        source: &str,
        payable_id: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String>;
    async fn transition_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        expected: PaymentAttemptStatus,
        next: PaymentAttemptStatus,
        updated_at_unix: u64,
    ) -> Result<PaymentAttemptRecord, String>;
    async fn terminate_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        expected: PaymentAttemptStatus,
        next: PaymentAttemptStatus,
        failure_code: Option<&str>,
        failure_message: Option<&str>,
        updated_at_unix: u64,
    ) -> Result<PaymentAttemptRecord, String>;
    async fn settle_attempt_from_query(
        &self,
        tenant_id: &str,
        transition: AttemptTransition,
        provider_trade_no: &str,
        settlement_event: EventEnvelope,
        enqueue_event: EventEnvelope,
    ) -> Result<PaymentAttemptRecord, String>;
    async fn finish_attempt_submission(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        next: PaymentAttemptStatus,
        provider_trade_no: Option<&str>,
        action: Option<&PaymentAction>,
        failure_code: Option<&str>,
        failure_message: Option<&str>,
        updated_at_unix: u64,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<PaymentAttemptRecord, String>;

    async fn create_notification(
        &self,
        notification: PaymentNotificationRecord,
    ) -> Result<CreateNotificationResult, String>;
    async fn get_notification(
        &self,
        binding_id: &PaymentBindingId,
        provider_event_id: &str,
    ) -> Result<Option<PaymentNotificationRecord>, String>;
    async fn get_notification_by_id(
        &self,
        tenant_id: &str,
        notification_id: &PaymentNotificationId,
    ) -> Result<Option<PaymentNotificationRecord>, String>;
    async fn list_notifications(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentNotificationRecord>, u64), String>;
    async fn apply_notification(
        &self,
        notification: PaymentNotificationRecord,
        transition: Option<AttemptTransition>,
        settlement_event: Option<EventEnvelope>,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<CreateNotificationResult, String>;

    async fn get_refund_by_out_refund_no(
        &self,
        tenant_id: &str,
        out_refund_no: &str,
    ) -> Result<Option<PaymentRefundRecord>, String>;
    async fn create_refund(
        &self,
        refund: PaymentRefundRecord,
    ) -> Result<PaymentRefundRecord, String>;
    async fn get_refund(
        &self,
        tenant_id: &str,
        refund_id: &PaymentRefundId,
    ) -> Result<Option<PaymentRefundRecord>, String>;
    async fn list_refunds_for_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<Vec<PaymentRefundRecord>, String>;
    async fn list_refunds(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentRefundRecord>, u64), String>;
    async fn list_stale_submitting_refunds(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentRefundRecord>, String>;
    async fn update_refund(
        &self,
        refund: PaymentRefundRecord,
        expected_status: PaymentRefundStatus,
    ) -> Result<PaymentRefundRecord, String>;
    async fn apply_refund_result(
        &self,
        refund: PaymentRefundRecord,
        expected_status: PaymentRefundStatus,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<PaymentRefundRecord, String>;

    /// Durable outbox append for transactional job enqueue (Plan C).
    /// Prefer folding into `finish_attempt_submission` / `apply_refund_result`
    /// when the producer already holds a business write.
    async fn append_outbox(&self, event: EventEnvelope) -> Result<(), String>;

    async fn payment_health(&self, tenant_id: &str, now_unix: u64)
        -> Result<PaymentHealth, String>;

    async fn list_attempts_between(
        &self,
        tenant_id: &str,
        from_unix: u64,
        to_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String>;

    async fn list_refunds_between(
        &self,
        tenant_id: &str,
        from_unix: u64,
        to_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentRefundRecord>, String>;
}
