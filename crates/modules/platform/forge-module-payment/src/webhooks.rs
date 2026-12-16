use crate::model::{PaymentAttemptRecord, PaymentNotificationRecord};
use crate::rate_limit::{PaymentRateLimiter, PaymentRateLimits};
use crate::service::{PaymentClock, PaymentIdGenerator};
use crate::store::{AttemptTransition, CreateNotificationResult, PaymentStore};
use crate::PaymentRuntime;
use forge_contracts::capability::TenantScope;
use forge_events::EventEnvelope;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    CreateRefundInput, PaymentAttemptStatus, PaymentError, PaymentNotificationId,
    PaymentNotificationStatus, PaymentOperatorService, PaymentRefundStatus, RawNotification,
    VerifiedNotification,
};
use forge_web_axum::{record_domain_failure, DOMAIN_WEBHOOK};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Clone)]
pub struct PaymentWebhookService {
    store: Arc<dyn PaymentStore>,
    runtime: Arc<PaymentRuntime>,
    clock: Arc<dyn PaymentClock>,
    ids: Arc<dyn PaymentIdGenerator>,
    rate_limiter: Option<Arc<dyn PaymentRateLimiter>>,
    rate_limits: PaymentRateLimits,
    operator: Option<Arc<dyn PaymentOperatorService>>,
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
            rate_limiter: None,
            rate_limits: PaymentRateLimits::default(),
            operator: None,
        }
    }

    pub fn with_operator(mut self, operator: Arc<dyn PaymentOperatorService>) -> Self {
        self.operator = Some(operator);
        self
    }

    pub fn with_rate_limiter(mut self, limiter: Arc<dyn PaymentRateLimiter>) -> Self {
        self.rate_limiter = Some(limiter);
        self
    }

    pub fn with_rate_limits(mut self, limits: PaymentRateLimits) -> Self {
        self.rate_limits = limits;
        self
    }

    async fn check_webhook_rate(
        &self,
        provider: &str,
        binding_id: &str,
    ) -> Result<(), PaymentError> {
        let Some(limiter) = &self.rate_limiter else {
            return Ok(());
        };
        let key = format!("payment:webhook:{provider}:{binding_id}");
        match limiter
            .hit(&key, self.rate_limits.webhook_per_minute, 60)
            .await
        {
            Ok(true) => Ok(()),
            Ok(false) => {
                forge_web_axum::record_domain_event("payment_rate_limit", "blocked");
                Err(PaymentError::RateLimited(format!(
                    "rate limit exceeded for {key}"
                )))
            }
            Err(PaymentError::Unavailable(message)) => Err(PaymentError::Unavailable(message)),
            Err(error) => Err(PaymentError::Unavailable(error.to_string())),
        }
    }

    /// Resolve the tenant that owns a public binding before touching tenant
    /// tables. Binding snapshots are in-memory, so this lookup itself is safe
    /// on the unauthenticated webhook boundary.
    async fn webhook_tenant(
        &self,
        provider: &str,
        binding_public_id: &str,
    ) -> Result<forge_kernel::core::TenantContext, PaymentError> {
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
        forge_kernel::core::TenantId::new(binding_runtime.binding.tenant_id.clone())
            .map(forge_kernel::core::TenantContext::Tenant)
            .map_err(|error| PaymentError::Internal(format!("binding tenant: {error}")))
    }

    pub async fn handle(
        &self,
        provider: &str,
        binding_public_id: &str,
        raw: RawNotification,
    ) -> Result<(), PaymentError> {
        let context = self.webhook_tenant(provider, binding_public_id).await?;
        forge_kernel::core::with_tenant(
            context,
            self.handle_bound(provider, binding_public_id, raw),
        )
        .await
    }

    async fn handle_bound(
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
        self.check_webhook_rate(provider.as_str(), binding_runtime.binding.id.as_str())
            .await?;
        let binding = binding_runtime.binding;
        let context = binding_runtime.context;
        let payload_sha256 = hex::encode(Sha256::digest(&raw.body));
        let verified = match binding_runtime
            .verifier
            .verify_notification(&context, raw)
            .await
        {
            Ok(verified) => verified,
            Err(error) => {
                record_domain_failure(DOMAIN_WEBHOOK);
                forge_web_axum::record_domain_event("payment_callback", "verify_failed");
                return Err(error);
            }
        };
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
                forge_web_axum::record_domain_event("payment_callback", "duplicate");
                return Ok(());
            }
            PaymentAttemptStatus::Expired => {
                if let Some(operator) = self.operator.as_ref() {
                    if verified.amount_minor != attempt.amount_minor
                        || verified.currency != attempt.currency
                    {
                        self.record_notification(
                            &binding,
                            Some(&attempt),
                            &verified,
                            PaymentNotificationStatus::Rejected,
                            &payload_sha256,
                            Some("PAYMENT_LATE_AMOUNT_MISMATCH"),
                            Some("late capture amount or currency mismatch"),
                            None,
                        )
                        .await?;
                        forge_web_axum::record_domain_event(
                            "payment_callback",
                            "late_amount_mismatch",
                        );
                        return Err(PaymentError::AmountMismatch(
                            "late capture amount or currency mismatch".into(),
                        ));
                    }
                    let outcome = operator
                        .refund_late_capture(
                            &binding.tenant_id,
                            CreateRefundInput {
                                attempt_id: attempt.id.clone(),
                                amount_minor: verified.amount_minor,
                                idempotency_key: format!("late-capture:{}", attempt.id.as_str()),
                                reason: Some("late capture after attempt expiry".into()),
                            },
                        )
                        .await;
                    match outcome {
                        Ok(result) => {
                            self.record_notification(
                                &binding,
                                Some(&attempt),
                                &verified,
                                PaymentNotificationStatus::Applied,
                                &payload_sha256,
                                Some("PAYMENT_LATE_CAPTURE_REFUND"),
                                Some("late capture refund scheduled"),
                                None,
                            )
                            .await?;
                            forge_web_axum::record_domain_event(
                                "payment_callback",
                                "late_captured_refund",
                            );
                            tracing::warn!(
                                attempt = attempt.id.as_str(),
                                refund = result.refund.id.as_str(),
                                "late payment capture refunded"
                            );
                            return Ok(());
                        }
                        Err(error) => {
                            self.record_notification(
                                &binding,
                                Some(&attempt),
                                &verified,
                                PaymentNotificationStatus::Rejected,
                                &payload_sha256,
                                Some("PAYMENT_LATE_CAPTURE_FAILED"),
                                Some(&error.to_string()),
                                None,
                            )
                            .await?;
                            forge_web_axum::record_domain_event(
                                "payment_callback",
                                "late_refund_failed",
                            );
                            return Err(error);
                        }
                    }
                }
                self.record_notification(
                    &binding,
                    Some(&attempt),
                    &verified,
                    PaymentNotificationStatus::Rejected,
                    &payload_sha256,
                    Some("PAYMENT_LATE_CALLBACK"),
                    Some("attempt already expired"),
                    None,
                )
                .await?;
                forge_web_axum::record_domain_event("payment_callback", "late_paid");
                return Err(PaymentError::Conflict("attempt is not payable".into()));
            }
            status => {
                forge_web_axum::record_domain_event("payment_callback", "rejected");
                return Err(PaymentError::Conflict(format!(
                    "attempt is not payable in status {status:?}"
                )));
            }
        };
        let event = EventEnvelope::new(
            TenantScope::from_raw(Some(binding.tenant_id.as_str()))
                .map_err(PaymentError::Internal)?,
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
        forge_web_axum::record_domain_event("payment_callback", "accepted");
        Ok(())
    }

    pub async fn handle_refund(
        &self,
        provider: &str,
        binding_public_id: &str,
        raw: RawNotification,
    ) -> Result<(), PaymentError> {
        let context = self.webhook_tenant(provider, binding_public_id).await?;
        forge_kernel::core::with_tenant(
            context,
            self.handle_refund_bound(provider, binding_public_id, raw),
        )
        .await
    }

    async fn handle_refund_bound(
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
        self.check_webhook_rate(provider.as_str(), binding_runtime.binding.id.as_str())
            .await?;
        let Some(refund_verifier) = binding_runtime.refund_verifier.clone() else {
            return Err(PaymentError::NotFound);
        };
        let binding = binding_runtime.binding;
        let context = binding_runtime.context;
        let verified = match refund_verifier
            .verify_refund_notification(&context, raw)
            .await
        {
            Ok(verified) => verified,
            Err(error) => {
                record_domain_failure(DOMAIN_WEBHOOK);
                forge_web_axum::record_domain_event("payment_callback", "verify_failed");
                return Err(error);
            }
        };
        let refund = self
            .store
            .get_refund_by_out_refund_no(&binding.tenant_id, &verified.out_refund_no)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        let attempt = self
            .store
            .get_attempt(&binding.tenant_id, &refund.attempt_id)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        if attempt.binding_id != binding.id
            || attempt.tenant_id != binding.tenant_id
            || attempt.provider != context.provider
            || attempt.out_trade_no != verified.out_trade_no
            || verified.merchant_id != context.merchant.merchant_id
            || verified.currency != attempt.currency
            || verified.total_amount_minor != attempt.amount_minor
        {
            forge_web_axum::record_domain_event("payment_refund", "rejected");
            return Err(PaymentError::NotFound);
        }
        if verified.amount_minor != refund.amount_minor || verified.currency != refund.currency {
            forge_web_axum::record_domain_event("payment_refund", "rejected");
            return Err(PaymentError::AmountMismatch(
                "refund notification amount or currency mismatch".into(),
            ));
        }
        // Re-read immediately before CAS so expected status is current.
        let refund = self
            .store
            .get_refund(&binding.tenant_id, &refund.id)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        let mapped = match verified.refund_status.as_str() {
            "SUCCESS" => PaymentRefundStatus::Succeeded,
            "ABNORMAL" => PaymentRefundStatus::Failed,
            "CLOSED" => PaymentRefundStatus::Closed,
            other => {
                return Err(PaymentError::ProviderRejected(format!(
                    "unsupported refund notification status {other}"
                )));
            }
        };
        if matches!(
            refund.status,
            PaymentRefundStatus::Succeeded | PaymentRefundStatus::Closed
        ) {
            forge_web_axum::record_domain_event("payment_refund", "stale");
            return Ok(());
        }
        let recovered = refund.status == PaymentRefundStatus::Failed
            && mapped == PaymentRefundStatus::Succeeded;
        if !matches!(
            refund.status,
            PaymentRefundStatus::Pending
                | PaymentRefundStatus::Unknown
                | PaymentRefundStatus::Submitting
                | PaymentRefundStatus::Failed
        ) {
            return Err(PaymentError::Conflict(format!(
                "refund is not updatable in status {}",
                refund.status.as_str()
            )));
        }
        if refund.status == PaymentRefundStatus::Failed && mapped != PaymentRefundStatus::Succeeded
        {
            forge_web_axum::record_domain_event("payment_refund", "stale");
            return Ok(());
        }
        let expected = refund.status;
        let mut updated = refund;
        updated.status = mapped;
        updated.provider_refund_id = Some(verified.provider_refund_id.clone());
        if mapped == PaymentRefundStatus::Failed {
            updated.failure_code = Some("PAYMENT_REFUND_ABNORMAL".into());
            updated.failure_message = Some("provider reported ABNORMAL refund".into());
        } else if matches!(
            mapped,
            PaymentRefundStatus::Succeeded | PaymentRefundStatus::Closed
        ) {
            updated.failure_code = None;
            updated.failure_message = None;
        }
        updated.updated_at_unix = self.clock.now_unix();
        let enqueue = (mapped == PaymentRefundStatus::Failed)
            .then(|| crate::service::refund_enqueue_event(&updated))
            .transpose()?;
        let refund_id = updated.id.clone();
        let tenant_id = binding.tenant_id.clone();
        match self
            .store
            .apply_refund_result(updated, expected, enqueue)
            .await
        {
            Ok(_) => {
                if recovered {
                    forge_web_axum::record_domain_event("payment_refund", "recovered");
                } else {
                    forge_web_axum::record_domain_event(
                        "payment_refund",
                        match mapped {
                            PaymentRefundStatus::Succeeded => "succeeded",
                            PaymentRefundStatus::Failed => "failed",
                            PaymentRefundStatus::Closed => "ack",
                            _ => "ack",
                        },
                    );
                }
                Ok(())
            }
            Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {
                let current = self
                    .store
                    .get_refund(&tenant_id, &refund_id)
                    .await
                    .map_err(PaymentError::Internal)?
                    .ok_or(PaymentError::NotFound)?;
                if matches!(
                    current.status,
                    PaymentRefundStatus::Succeeded | PaymentRefundStatus::Closed
                ) {
                    forge_web_axum::record_domain_event("payment_refund", "stale");
                    Ok(())
                } else {
                    Err(PaymentError::Conflict(error))
                }
            }
            Err(error) if error.contains("PAYMENT_AMOUNT_MISMATCH") => {
                forge_web_axum::record_domain_event("payment_refund", "over_refund");
                Err(PaymentError::AmountMismatch(error))
            }
            Err(error) => Err(PaymentError::Internal(error)),
        }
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
        let result = self
            .store
            .apply_notification(notification, transition, event, enqueue)
            .await
            .map_err(PaymentError::Internal)?;
        match result {
            CreateNotificationResult::Created(_) => {
                if status == PaymentNotificationStatus::Rejected {
                    forge_web_axum::record_domain_event("payment_callback", "rejected");
                }
                Ok(())
            }
            CreateNotificationResult::Duplicate(_) => Ok(()),
        }
    }
}
