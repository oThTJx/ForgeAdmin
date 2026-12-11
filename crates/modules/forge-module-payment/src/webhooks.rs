use crate::model::{PaymentAttemptRecord, PaymentNotificationRecord};
use crate::service::{PaymentClock, PaymentIdGenerator};
use crate::store::{AttemptTransition, CreateNotificationResult, PaymentStore};
use crate::PaymentRuntime;
use forge_events::EventEnvelope;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    PaymentAttemptStatus, PaymentError, PaymentNotificationId, PaymentNotificationStatus,
    RawNotification, VerifiedNotification,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Clone)]
pub struct PaymentWebhookService {
    store: Arc<dyn PaymentStore>,
    runtime: Arc<PaymentRuntime>,
    clock: Arc<dyn PaymentClock>,
    ids: Arc<dyn PaymentIdGenerator>,
}

impl PaymentWebhookService {
    pub fn new(
        store: Arc<dyn PaymentStore>,
        runtime: Arc<PaymentRuntime>,
        clock: Arc<dyn PaymentClock>,
        ids: Arc<dyn PaymentIdGenerator>,
    ) -> Self {
        Self {
            store,
            runtime,
            clock,
            ids,
        }
    }

    pub async fn handle(
        &self,
        provider: &str,
        binding_public_id: &str,
        raw: RawNotification,
    ) -> Result<(), PaymentError> {
        let provider = ProviderKey::parse(provider)
            .map_err(|error| PaymentError::InvalidRequest(error.to_string()))?;
        let (_, binding_runtime) = self
            .runtime
            .binding_by_public_id(binding_public_id)
            .await
            .ok_or(PaymentError::NotFound)?;
        if binding_runtime.context.provider != provider {
            return Err(PaymentError::ProviderRejected(
                "provider does not match binding".into(),
            ));
        }
        let binding = binding_runtime.binding;
        let context = binding_runtime.context;
        let payload_sha256 = hex::encode(Sha256::digest(&raw.body));
        let verified = binding_runtime
            .verifier
            .verify_notification(&context, raw)
            .await?;
        let attempt = self
            .store
            .get_attempt_by_out_trade_no(&binding.tenant_id, &verified.out_trade_no)
            .await
            .map_err(PaymentError::Internal)?;
        let Some(attempt) = attempt else {
            self.record_notification(
                &binding,
                None,
                &verified,
                PaymentNotificationStatus::Orphaned,
                &payload_sha256,
                Some("PAYMENT_NOT_FOUND"),
                Some("notification does not match a local attempt"),
                None,
            )
            .await?;
            return Err(PaymentError::NotFound);
        };
        if attempt.binding_id != binding.id
            || attempt.tenant_id != binding.tenant_id
            || attempt.provider != context.provider
        {
            self.record_notification(
                &binding,
                None,
                &verified,
                PaymentNotificationStatus::Orphaned,
                &payload_sha256,
                Some("PAYMENT_NOT_FOUND"),
                Some("notification does not belong to this payment binding"),
                None,
            )
            .await?;
            return Err(PaymentError::NotFound);
        }
        if verified.merchant_id != context.merchant.merchant_id {
            self.record_notification(
                &binding,
                Some(&attempt),
                &verified,
                PaymentNotificationStatus::Rejected,
                &payload_sha256,
                Some("PAYMENT_MERCHANT_MISMATCH"),
                Some("notification merchant mismatch"),
                None,
            )
            .await?;
            return Err(PaymentError::MerchantMismatch(
                "notification merchant mismatch".into(),
            ));
        }
        if verified.app_id != context.application.app_id {
            self.record_notification(
                &binding,
                Some(&attempt),
                &verified,
                PaymentNotificationStatus::Rejected,
                &payload_sha256,
                Some("PAYMENT_MERCHANT_MISMATCH"),
                Some("notification application mismatch"),
                None,
            )
            .await?;
            return Err(PaymentError::MerchantMismatch(
                "notification application mismatch".into(),
            ));
        }
        if verified.amount_minor != attempt.amount_minor || verified.currency != attempt.currency {
            self.record_notification(
                &binding,
                Some(&attempt),
                &verified,
                PaymentNotificationStatus::Rejected,
                &payload_sha256,
                Some("PAYMENT_AMOUNT_MISMATCH"),
                Some("notification amount mismatch"),
                None,
            )
            .await?;
            return Err(PaymentError::AmountMismatch(
                "notification amount mismatch".into(),
            ));
        }
        if !verified.succeeded {
            self.record_notification(
                &binding,
                Some(&attempt),
                &verified,
                PaymentNotificationStatus::Rejected,
                &payload_sha256,
                Some("PAYMENT_PROVIDER_REJECTED"),
                Some("notification is not successful"),
                None,
            )
            .await?;
            return Err(PaymentError::ProviderRejected(
                "notification is not successful".into(),
            ));
        }
        let now = self.clock.now_unix();
        let transition = match attempt.status {
            PaymentAttemptStatus::Pending | PaymentAttemptStatus::Unknown => {
                Some(AttemptTransition {
                    attempt_id: attempt.id.clone(),
                    expected: attempt.status,
                    next: PaymentAttemptStatus::Paid,
                    updated_at_unix: now,
                    paid_at_unix: Some(now),
                })
            }
            PaymentAttemptStatus::Paid => {
                // The attempt is already settled. Record the delivery for
                // operations, but never emit a second settlement event: the
                // callback is a duplicate (or a later state for the same trade).
                self.record_notification(
                    &binding,
                    Some(&attempt),
                    &verified,
                    PaymentNotificationStatus::Duplicate,
                    &payload_sha256,
                    None,
                    None,
                    None,
                )
                .await?;
                return Ok(());
            }
            status => {
                return Err(PaymentError::Conflict(format!(
                    "attempt is not payable in status {status:?}"
                )));
            }
        };
        let event = EventEnvelope::new(
            "payment.settled",
            json!({
                "tenant_id": &binding.tenant_id,
                "provider": provider.as_str(),
                "binding_id": binding.id.as_str(),
                "event_id": &verified.provider_event_id,
                "provider_trade_no": &verified.provider_trade_no,
                "merchant_id": &verified.merchant_id,
                "app_id": &verified.app_id,
                "seller_id": &verified.seller_id,
                "attempt_id": attempt.id.as_str(),
                "source": &attempt.source,
                "payable_id": &attempt.payable_id,
                "out_trade_no": &attempt.out_trade_no,
                "amount_minor": attempt.amount_minor,
                "currency": &attempt.currency,
                "trade_state": &verified.trade_state,
            }),
        );
        self.record_notification(
            &binding,
            Some(&attempt),
            &verified,
            PaymentNotificationStatus::Applied,
            &payload_sha256,
            None,
            None,
            Some((transition, event)),
        )
        .await?;
        Ok(())
    }

    async fn record_notification(
        &self,
        binding: &crate::model::PaymentBindingRecord,
        attempt: Option<&PaymentAttemptRecord>,
        verified: &VerifiedNotification,
        status: PaymentNotificationStatus,
        payload_sha256: &str,
        error_code: Option<&str>,
        error_message: Option<&str>,
        settlement: Option<(Option<AttemptTransition>, EventEnvelope)>,
    ) -> Result<(), PaymentError> {
        let now = self.clock.now_unix();
        let notification = PaymentNotificationRecord {
            id: PaymentNotificationId::new(self.ids.next_id("ntf")),
            tenant_id: binding.tenant_id.clone(),
            binding_id: binding.id.clone(),
            attempt_id: attempt.map(|attempt| attempt.id.clone()),
            provider_event_id: verified.provider_event_id.clone(),
            event_type: "payment.notify".into(),
            payload_sha256: payload_sha256.into(),
            sanitized_payload_json: json!({
                "merchant_id": verified.merchant_id,
                "app_id": verified.app_id,
                "out_trade_no": verified.out_trade_no,
                "amount_minor": verified.amount_minor,
                "currency": verified.currency,
                "trade_state": verified.trade_state,
            }),
            status,
            error_code: error_code.map(str::to_string),
            error_message: error_message.map(str::to_string),
            verified_at_unix: Some(now),
            processed_at_unix: settlement.as_ref().map(|_| now),
            created_at_unix: now,
        };
        let (transition, event) = match settlement {
            Some((transition, event)) => (transition, Some(event)),
            None => (None, None),
        };
        let enqueue = match &event {
            Some(settlement) => Some(
                crate::settlement_job_enqueue_event(settlement).map_err(PaymentError::Internal)?,
            ),
            None => None,
        };
        match self
            .store
            .apply_notification(notification, transition, event, enqueue)
            .await
            .map_err(PaymentError::Internal)?
        {
            CreateNotificationResult::Created(_) | CreateNotificationResult::Duplicate(_) => Ok(()),
        }
    }
}
