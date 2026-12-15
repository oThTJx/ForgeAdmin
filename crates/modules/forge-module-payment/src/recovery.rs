use crate::rate_limit::PaymentRateLimiter;
use crate::service::{PaymentClock, SystemPaymentClock};
use crate::store::PaymentStore;
use forge_jobs::{EnqueueOptions, JobEnvelope, JobQueue};
use forge_module_payment_api::{PaymentAttemptStatus, PaymentError, PaymentRefundStatus};
use std::sync::Arc;
use tracing::warn;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub attempts_recovered: usize,
    pub refunds_recovered: usize,
}

#[derive(Clone)]
pub struct PaymentRecovery {
    store: Arc<dyn PaymentStore>,
    jobs: Arc<dyn JobQueue>,
    clock: Arc<dyn PaymentClock>,
    rate_limiter: Option<Arc<dyn PaymentRateLimiter>>,
}

impl PaymentRecovery {
    pub fn new(store: Arc<dyn PaymentStore>, jobs: Arc<dyn JobQueue>) -> Self {
        Self::with_clock(store, jobs, Arc::new(SystemPaymentClock))
    }

    pub fn with_clock(
        store: Arc<dyn PaymentStore>,
        jobs: Arc<dyn JobQueue>,
        clock: Arc<dyn PaymentClock>,
    ) -> Self {
        Self {
            store,
            jobs,
            clock,
            rate_limiter: None,
        }
    }

    pub fn with_rate_limiter(mut self, limiter: Arc<dyn PaymentRateLimiter>) -> Self {
        self.rate_limiter = Some(limiter);
        self
    }

    pub async fn recover(
        &self,
        older_than_secs: u64,
        limit: u64,
    ) -> Result<RecoveryReport, PaymentError> {
        let now = self.clock.now_unix();
        let cutoff = now.saturating_sub(older_than_secs);
        let limit = limit.clamp(1, 1_000);
        let mut report = RecoveryReport::default();

        for attempt in self
            .store
            .list_stale_submitting_attempts(cutoff, limit)
            .await
            .map_err(PaymentError::Internal)?
        {
            if attempt.status == PaymentAttemptStatus::Submitting {
                self.store
                    .transition_attempt(
                        &attempt.tenant_id,
                        &attempt.id,
                        PaymentAttemptStatus::Submitting,
                        PaymentAttemptStatus::Unknown,
                        now,
                    )
                    .await
                    .map_err(PaymentError::Internal)?;
                report.attempts_recovered += 1;
            }
            let job = JobEnvelope::new(
                crate::tenant_scope(&attempt.tenant_id)?,
                crate::JOB_PAYMENT_RECONCILE,
                serde_json::json!({
                    "tenant_id": &attempt.tenant_id,
                    "attempt_id": attempt.id.as_str(),
                }),
            );
            let options =
                EnqueueOptions::new().unique_key(format!("payment:reconcile:{}", attempt.id));
            self.jobs
                .enqueue_with(job, options)
                .await
                .map_err(|error| PaymentError::Internal(error.to_string()))?;
        }

        for refund in self
            .store
            .list_stale_submitting_refunds(cutoff, limit)
            .await
            .map_err(PaymentError::Internal)?
        {
            if refund.status == PaymentRefundStatus::Submitting {
                let mut recovered = refund.clone();
                recovered.status = PaymentRefundStatus::Unknown;
                recovered.failure_code = Some("PAYMENT_RECOVERY_UNKNOWN".into());
                recovered.failure_message =
                    Some("process interrupted while refund request was in flight".into());
                recovered.updated_at_unix = now;
                self.store
                    .apply_refund_result(recovered, PaymentRefundStatus::Submitting, None)
                    .await
                    .map_err(PaymentError::Internal)?;
                report.refunds_recovered += 1;
            }
            let job = JobEnvelope::new(
                crate::tenant_scope(&refund.tenant_id)?,
                crate::JOB_PAYMENT_REFUND,
                serde_json::json!({
                    "tenant_id": &refund.tenant_id,
                    "refund_id": refund.id.as_str(),
                }),
            );
            let options = EnqueueOptions::new().unique_key(format!("payment:refund:{}", refund.id));
            self.jobs
                .enqueue_with(job, options)
                .await
                .map_err(|error| PaymentError::Internal(error.to_string()))?;
        }

        for attempt in self
            .store
            .list_expirable_attempts(now, limit)
            .await
            .map_err(PaymentError::Internal)?
        {
            // Reconcile accepts only Pending|Unknown. Promote Submitting first.
            if attempt.status == PaymentAttemptStatus::Submitting {
                match self
                    .store
                    .transition_attempt(
                        &attempt.tenant_id,
                        &attempt.id,
                        PaymentAttemptStatus::Submitting,
                        PaymentAttemptStatus::Unknown,
                        now,
                    )
                    .await
                {
                    Ok(_) => {}
                    Err(error) if error.starts_with("PAYMENT_STATE_CONFLICT") => {}
                    Err(error) => return Err(PaymentError::Internal(error)),
                }
            }
            let job = JobEnvelope::new(
                crate::tenant_scope(&attempt.tenant_id)?,
                crate::JOB_PAYMENT_RECONCILE,
                serde_json::json!({
                    "tenant_id": &attempt.tenant_id,
                    "attempt_id": attempt.id.as_str(),
                }),
            );
            let options =
                EnqueueOptions::new().unique_key(format!("payment:reconcile:{}", attempt.id));
            self.jobs
                .enqueue_with(job, options)
                .await
                .map_err(|error| PaymentError::Internal(error.to_string()))?;
        }

        if let Some(limiter) = &self.rate_limiter {
            let cutoff = now.saturating_sub(86_400);
            if let Err(error) = limiter.prune_before(cutoff, 1_000).await {
                warn!(error = %error, "payment rate limiter prune failed");
            }
        }

        Ok(report)
    }
}
