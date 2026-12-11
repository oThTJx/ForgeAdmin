use crate::service::{PaymentClock, SystemPaymentClock};
use crate::store::{AttemptTransition, PaymentStore};
use crate::{PaymentMethodRuntime, PaymentRuntime};
use forge_events::EventEnvelope;
use forge_module_payment_api::{
    PaymentAttemptId, PaymentAttemptStatus, PaymentClose, PaymentError, PaymentQuery,
    PaymentQueryResult, PaymentRefundId, PaymentRefundStatus, PaymentStatus, RefundQuery,
    PAYMENT_ORDER_NOT_FOUND_GRACE_SECS,
};
use serde_json::json;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct ReconcileResult {
    pub attempt: crate::PaymentAttemptRecord,
    pub provider_status: PaymentAttemptStatus,
    pub trade_state: String,
    pub provider_trade_no: Option<String>,
}

#[derive(Clone)]
pub struct PaymentReconciler {
    store: Arc<dyn PaymentStore>,
    runtime: Arc<PaymentRuntime>,
    clock: Arc<dyn PaymentClock>,
}

impl PaymentReconciler {
    pub fn new(store: Arc<dyn PaymentStore>, runtime: Arc<PaymentRuntime>) -> Self {
        Self {
            store,
            runtime,
            clock: Arc::new(SystemPaymentClock),
        }
    }

    pub fn with_clock(
        store: Arc<dyn PaymentStore>,
        runtime: Arc<PaymentRuntime>,
        clock: Arc<dyn PaymentClock>,
    ) -> Self {
        Self {
            store,
            runtime,
            clock,
        }
    }

    pub async fn reconcile(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<ReconcileResult, PaymentError> {
        let attempt = self
            .store
            .get_attempt(tenant_id, attempt_id)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        if !matches!(
            attempt.status,
            PaymentAttemptStatus::Pending | PaymentAttemptStatus::Unknown
        ) {
            return Err(PaymentError::Conflict(format!(
                "only pending or unknown attempts can be reconciled; found {}",
                attempt.status.as_str()
            )));
        }
        let snapshot = self.runtime.current(tenant_id).await.ok_or_else(|| {
            PaymentError::PaymentConfigUnavailable(
                "payment configuration has not been applied".into(),
            )
        })?;
        let method = snapshot
            .method(attempt.method_id.as_str())
            .cloned()
            .ok_or_else(|| {
                PaymentError::Conflict(
                    "the payment method no longer exists in the active configuration".into(),
                )
            })?;
        validate_attempt_identity(&attempt, &method)?;

        let now = self.clock.now_unix();
        let provider = match method
            .adapter
            .query_order(
                &method.context,
                &PaymentQuery {
                    out_trade_no: Some(attempt.out_trade_no.clone()),
                    provider_trade_no: attempt.provider_trade_no.clone(),
                },
            )
            .await
        {
            Ok(value) => value,
            Err(PaymentError::OrderNotFound(message)) => {
                if now.saturating_sub(attempt.created_at_unix) >= PAYMENT_ORDER_NOT_FOUND_GRACE_SECS
                {
                    let expired = match self
                        .store
                        .terminate_attempt(
                            tenant_id,
                            attempt_id,
                            attempt.status,
                            PaymentAttemptStatus::Expired,
                            Some("PAYMENT_ORDER_NOT_FOUND"),
                            Some(&message),
                            now,
                        )
                        .await
                    {
                        Ok(attempt) => attempt,
                        Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {
                            self.converged_attempt(tenant_id, attempt_id).await?
                        }
                        Err(error) => return Err(PaymentError::Internal(error)),
                    };
                    forge_web_axum::record_domain_event("payment_reconcile", "order_not_found");
                    forge_web_axum::record_domain_event("payment", "expired");
                    return Ok(ReconcileResult {
                        attempt: expired,
                        provider_status: PaymentStatus::Unknown,
                        trade_state: "ORDER_NOT_FOUND".into(),
                        provider_trade_no: None,
                    });
                }
                forge_web_axum::record_domain_event("payment_reconcile", "order_not_found");
                return Err(PaymentError::OrderNotFound(message));
            }
            Err(error) => return Err(error),
        };
        validate_provider_result(&attempt, &provider)?;
        if matches!(provider.status, PaymentStatus::Pending | PaymentStatus::Unknown)
            && attempt
                .expires_at_unix
                .is_some_and(|expires| now >= expires)
        {
            if !method.adapter.capabilities().close_order {
                return Err(PaymentError::UnsupportedCapability(
                    "provider cannot close an expired order".into(),
                ));
            }
            method
                .adapter
                .close_order(
                    &method.context,
                    &PaymentClose {
                        out_trade_no: attempt.out_trade_no.clone(),
                    },
                )
                .await?;
            let expired = match self
                .store
                .transition_attempt(
                    tenant_id,
                    attempt_id,
                    attempt.status,
                    PaymentAttemptStatus::Expired,
                    now,
                )
                .await
            {
                Ok(attempt) => attempt,
                Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {
                    self.converged_attempt(tenant_id, attempt_id).await?
                }
                Err(error) => return Err(PaymentError::Internal(error)),
            };
            forge_web_axum::record_domain_event("payment_reconcile", "expired");
            forge_web_axum::record_domain_event("payment", "expired");
            return Ok(ReconcileResult {
                attempt: expired,
                provider_status: provider.status,
                trade_state: provider.trade_state,
                provider_trade_no: provider.provider_trade_no,
            });
        }
        let next = reconciliation_status(provider.status)?;
        if next == attempt.status {
            return Ok(ReconcileResult {
                attempt,
                provider_status: provider.status,
                trade_state: provider.trade_state,
                provider_trade_no: provider.provider_trade_no,
            });
        }

        let transition = AttemptTransition {
            attempt_id: attempt.id.clone(),
            expected: attempt.status,
            next,
            updated_at_unix: now,
            paid_at_unix: (next == PaymentAttemptStatus::Paid).then_some(now),
        };
        let settled = if next == PaymentAttemptStatus::Paid {
            let provider_trade_no = provider.provider_trade_no.as_deref().ok_or_else(|| {
                PaymentError::ProviderRejected(
                    "paid provider query did not return a transaction number".into(),
                )
            })?;
            let event =
                settlement_event(&attempt, &method, provider_trade_no, &provider.trade_state);
            let enqueue = crate::settlement_job_enqueue_event(&event)
                .map_err(PaymentError::Internal)?;
            match self
                .store
                .settle_attempt_from_query(
                    tenant_id,
                    transition,
                    provider_trade_no,
                    event,
                    enqueue,
                )
                .await
            {
                Ok(attempt) => attempt,
                Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {
                    self.converged_attempt(tenant_id, attempt_id).await?
                }
                Err(error) => return Err(PaymentError::Internal(error)),
            }
        } else {
            match self
                .store
                .transition_attempt(
                    tenant_id,
                    attempt_id,
                    transition.expected,
                    transition.next,
                    transition.updated_at_unix,
                )
                .await
            {
                Ok(attempt) => attempt,
                Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {
                    self.converged_attempt(tenant_id, attempt_id).await?
                }
                Err(error) => return Err(PaymentError::Internal(error)),
            }
        };
        Ok(ReconcileResult {
            attempt: settled,
            provider_status: provider.status,
            trade_state: provider.trade_state,
            provider_trade_no: provider.provider_trade_no,
        })
    }

    pub async fn reconcile_refund(
        &self,
        tenant_id: &str,
        refund_id: &PaymentRefundId,
    ) -> Result<crate::PaymentRefundRecord, PaymentError> {
        let refund = self
            .store
            .get_refund(tenant_id, refund_id)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        if matches!(
            refund.status,
            PaymentRefundStatus::Succeeded
                | PaymentRefundStatus::Failed
                | PaymentRefundStatus::Closed
        ) {
            return Ok(refund);
        }
        let attempt = self
            .store
            .get_attempt(tenant_id, &refund.attempt_id)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        let snapshot = self.runtime.current(tenant_id).await.ok_or_else(|| {
            PaymentError::PaymentConfigUnavailable(
                "payment configuration has not been applied".into(),
            )
        })?;
        let method = snapshot
            .method(attempt.method_id.as_str())
            .cloned()
            .ok_or_else(|| {
                PaymentError::Conflict(
                    "the payment method no longer exists in the active configuration".into(),
                )
            })?;
        validate_attempt_identity(&attempt, &method)?;
        let result = method
            .adapter
            .query_refund(
                &method.context,
                &RefundQuery {
                    out_refund_no: refund.out_refund_no.clone(),
                    provider_refund_id: refund.provider_refund_id.clone(),
                },
            )
            .await?;
        if result.amount_minor != refund.amount_minor || result.currency != refund.currency {
            return Err(PaymentError::AmountMismatch(
                "provider refund amount or currency mismatch".into(),
            ));
        }
        let mut updated = refund.clone();
        updated.status = result.status;
        updated.provider_refund_id = result.provider_refund_id;
        updated.updated_at_unix = self.clock.now_unix();
        self.store
            .apply_refund_result(updated, refund.status, None)
            .await
            .map_err(PaymentError::Internal)
    }

    async fn converged_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<crate::PaymentAttemptRecord, PaymentError> {
        let attempt = self
            .store
            .get_attempt(tenant_id, attempt_id)
            .await
            .map_err(PaymentError::Internal)?
            .ok_or(PaymentError::NotFound)?;
        if matches!(
            attempt.status,
            PaymentAttemptStatus::Paid
                | PaymentAttemptStatus::Failed
                | PaymentAttemptStatus::Closed
                | PaymentAttemptStatus::Expired
        ) {
            Ok(attempt)
        } else {
            Err(PaymentError::Conflict(
                "payment state changed while reconciliation was in flight".into(),
            ))
        }
    }
}

fn validate_attempt_identity(
    attempt: &crate::PaymentAttemptRecord,
    method: &PaymentMethodRuntime,
) -> Result<(), PaymentError> {
    let identity_matches = method.method.tenant_id == attempt.tenant_id
        && method.binding.id == attempt.binding_id
        && method.method.provider == attempt.provider
        && method.method.scene == attempt.scene
        && method.context.application.id.as_str() == attempt.application_id
        && method.context.merchant.id.as_str() == attempt.merchant_credential_id;
    if identity_matches {
        Ok(())
    } else {
        Err(PaymentError::Conflict(
            "active payment method no longer matches the attempt configuration identity".into(),
        ))
    }
}

fn validate_provider_result(
    attempt: &crate::PaymentAttemptRecord,
    result: &PaymentQueryResult,
) -> Result<(), PaymentError> {
    if result.amount_minor != Some(attempt.amount_minor)
        || result.currency.as_deref() != Some(attempt.currency.as_str())
    {
        return Err(PaymentError::AmountMismatch(
            "provider query amount or currency does not match the payment attempt".into(),
        ));
    }
    Ok(())
}

fn reconciliation_status(
    status: PaymentAttemptStatus,
) -> Result<PaymentAttemptStatus, PaymentError> {
    match status {
        PaymentAttemptStatus::Pending
        | PaymentAttemptStatus::Unknown
        | PaymentAttemptStatus::Paid
        | PaymentAttemptStatus::Failed
        | PaymentAttemptStatus::Closed
        | PaymentAttemptStatus::Expired => Ok(status),
        other => Err(PaymentError::ProviderRejected(format!(
            "provider query returned invalid payment status {}",
            other.as_str()
        ))),
    }
}

fn settlement_event(
    attempt: &crate::PaymentAttemptRecord,
    method: &PaymentMethodRuntime,
    provider_trade_no: &str,
    trade_state: &str,
) -> EventEnvelope {
    EventEnvelope::new(
        "payment.settled",
        json!({
            "tenant_id": &attempt.tenant_id,
            "provider": attempt.provider.as_str(),
            "binding_id": attempt.binding_id.as_str(),
            "event_id": format!("query:{}", attempt.out_trade_no),
            "provider_trade_no": provider_trade_no,
            "merchant_id": method.context.merchant.merchant_id,
            "app_id": method.context.application.app_id,
            "seller_id": method.context.merchant.merchant_id,
            "attempt_id": attempt.id.as_str(),
            "source": &attempt.source,
            "payable_id": &attempt.payable_id,
            "out_trade_no": &attempt.out_trade_no,
            "amount_minor": attempt.amount_minor,
            "currency": &attempt.currency,
            "trade_state": trade_state,
        }),
    )
}
