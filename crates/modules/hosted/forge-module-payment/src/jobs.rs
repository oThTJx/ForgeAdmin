use forge_contracts::capability::TenantScope;
use forge_events::EventEnvelope;
use forge_jobs::{
    enqueue_requested_event, JobDefinition, JobEnqueueRequest, JobError, JobFuture, JobHandler,
    JobInvokeContext,
};
use forge_module_payment_api::{
    PaymentAttemptId, PaymentError, PaymentRefundId, PaymentSettlementSink, SettlementOutcome,
    SettlementSinkRegistry, VerifiedNotification, VerifiedSettlement,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub const JOB_PAYMENT_SETTLED: &str = "payment.settled";
pub const JOB_PAYMENT_RECONCILE: &str = "payment.reconcile";
pub const JOB_PAYMENT_REFUND: &str = "payment.refund";
pub const JOB_PAYMENT_RECOVER: &str = "payment.recover";

/// Build the transactional enqueue companion for a `payment.settled` domain event.
pub fn settlement_job_enqueue_event(settlement: &EventEnvelope) -> Result<EventEnvelope, String> {
    // The settlement payload names the tenant the settlement belongs to; the
    // resulting job must stay inside it (ADR-031 §7).
    let raw_tenant = settlement
        .payload
        .get("tenant_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let tenant = TenantScope::from_raw(raw_tenant)
        .map_err(|error| format!("payment.settled invalid tenant: {error}"))?;
    enqueue_requested_event(JobEnqueueRequest {
        tenant,
        name: JOB_PAYMENT_SETTLED.into(),
        payload: settlement.payload.clone(),
        unique_key: format!("payment.settled:{}", settlement.id),
        priority: 0,
        available_at_ms: None,
        actor: None,
        trace_context: None,
        schedule_id: None,
        enqueue_id: None,
    })
    .map_err(|error| error.to_string())
}

pub struct PaymentSettlementJob {
    sinks: Arc<SettlementSinkRegistry>,
}

impl PaymentSettlementJob {
    pub fn new(sinks: Arc<SettlementSinkRegistry>) -> Self {
        Self { sinks }
    }

    pub fn definition() -> JobDefinition {
        JobDefinition::new(JOB_PAYMENT_SETTLED)
            .permission("payment.reconcile")
            .max_attempts(8)
            .retryable(true)
    }
}

impl JobHandler for PaymentSettlementJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let event = settlement_from_payload(&ctx.payload)?;
            let sink: Arc<dyn PaymentSettlementSink> =
                self.sinks.require(&event.source).map_err(|error| {
                    forge_web_axum::record_domain_event("payment_settlement", "retry");
                    JobError::Message(error.to_string())
                })?;
            let outcome = sink.payment_settled(event).await.map_err(|error| {
                if matches!(error, PaymentError::Conflict(_)) {
                    forge_web_axum::record_domain_event("payment_settlement", "conflict");
                } else {
                    forge_web_axum::record_domain_event("payment_settlement", "retry");
                }
                JobError::Message(error.code().to_string())
            })?;
            let status = match outcome {
                SettlementOutcome::Applied => {
                    forge_web_axum::record_domain_event("payment_settlement", "applied");
                    "applied"
                }
                SettlementOutcome::AlreadyApplied => {
                    forge_web_axum::record_domain_event("payment_settlement", "already_applied");
                    "already_applied"
                }
            };
            Ok(json!({ "status": status }))
        })
    }
}

pub struct PaymentReconcileJob {
    reconciler: Arc<crate::PaymentReconciler>,
}

impl PaymentReconcileJob {
    pub fn new(reconciler: Arc<crate::PaymentReconciler>) -> Self {
        Self { reconciler }
    }

    pub fn definition() -> JobDefinition {
        JobDefinition::new(JOB_PAYMENT_RECONCILE)
            .permission("payment.reconcile")
            .max_attempts(8)
            .retryable(true)
    }
}

impl JobHandler for PaymentReconcileJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let tenant_id = required_text(&ctx.payload, "tenant_id")?;
            let attempt_id = PaymentAttemptId::parse(required_text(&ctx.payload, "attempt_id")?)
                .map_err(|error| JobError::Message(error.to_string()))?;
            let result = self
                .reconciler
                .reconcile(&tenant_id, &attempt_id)
                .await
                .map_err(|error| {
                    forge_web_axum::record_domain_event("payment_reconcile", "retry");
                    match error {
                        PaymentError::NotFound => JobError::Message("PAYMENT_NOT_FOUND".into()),
                        other => JobError::Message(other.code().into()),
                    }
                })?;
            forge_web_axum::record_domain_event("payment_reconcile", "converged");
            Ok(json!({
                "attempt_id": result.attempt.id.as_str(),
                "status": result.attempt.status.as_str(),
                "provider_status": result.provider_status.as_str(),
            }))
        })
    }
}

pub struct PaymentRefundJob {
    reconciler: Arc<crate::PaymentReconciler>,
}

impl PaymentRefundJob {
    pub fn new(reconciler: Arc<crate::PaymentReconciler>) -> Self {
        Self { reconciler }
    }

    pub fn definition() -> JobDefinition {
        JobDefinition::new(JOB_PAYMENT_REFUND)
            .permission("payment.refund")
            .max_attempts(8)
            .retryable(true)
    }
}

impl JobHandler for PaymentRefundJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let tenant_id = required_text(&ctx.payload, "tenant_id")?;
            let refund_id = PaymentRefundId::parse(required_text(&ctx.payload, "refund_id")?)
                .map_err(|error| JobError::Message(error.to_string()))?;
            let refund = self
                .reconciler
                .reconcile_refund(&tenant_id, &refund_id)
                .await
                .map_err(|error| JobError::Message(error.code().into()))?;
            let outcome = match refund.status {
                forge_module_payment_api::PaymentRefundStatus::Succeeded => "succeeded",
                forge_module_payment_api::PaymentRefundStatus::Failed
                | forge_module_payment_api::PaymentRefundStatus::Closed => "failed",
                _ => "pending",
            };
            forge_web_axum::record_domain_event("payment_refund", outcome);
            Ok(json!({
                "refund_id": refund.id.as_str(),
                "status": refund.status.as_str(),
            }))
        })
    }
}

pub struct PaymentRecoveryJob {
    recovery: Arc<crate::PaymentRecovery>,
}

impl PaymentRecoveryJob {
    pub fn new(recovery: Arc<crate::PaymentRecovery>) -> Self {
        Self { recovery }
    }

    pub fn definition() -> JobDefinition {
        JobDefinition::new(JOB_PAYMENT_RECOVER)
            .permission("payment.reconcile")
            .max_attempts(5)
            .retryable(true)
    }
}

impl JobHandler for PaymentRecoveryJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let older_than_secs = ctx
                .payload
                .get("older_than_secs")
                .and_then(Value::as_u64)
                .unwrap_or(300);
            let limit = ctx
                .payload
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(100);
            let report = self
                .recovery
                .recover(older_than_secs, limit)
                .await
                .map_err(|error| {
                    forge_web_axum::record_domain_event("payment_recovery", "retry");
                    JobError::Message(error.code().into())
                })?;
            forge_web_axum::record_domain_event("payment_recovery", "converged");
            Ok(json!({
                "attempts_recovered": report.attempts_recovered,
                "refunds_recovered": report.refunds_recovered,
            }))
        })
    }
}

fn required_text(payload: &Value, key: &str) -> Result<String, JobError> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| JobError::Message(format!("{JOB_PAYMENT_RECONCILE} missing {key}")))
}

fn settlement_from_payload(payload: &Value) -> Result<VerifiedSettlement, JobError> {
    let text = |key: &str| {
        payload
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| JobError::Message(format!("payment.settled missing {key}")))
    };
    let amount_minor = payload
        .get("amount_minor")
        .and_then(Value::as_i64)
        .filter(|value| *value > 0)
        .ok_or_else(|| JobError::Message("payment.settled missing amount_minor".into()))?;
    Ok(VerifiedSettlement {
        tenant_id: text("tenant_id")?,
        source: text("source")?,
        payable_id: text("payable_id")?,
        attempt_id: PaymentAttemptId::parse(text("attempt_id")?)
            .map_err(|error| JobError::Message(error.to_string()))?,
        notification: VerifiedNotification {
            provider_event_id: text("event_id")?,
            provider_trade_no: text("provider_trade_no")?,
            out_trade_no: text("out_trade_no")?,
            merchant_id: text("merchant_id")?,
            app_id: text("app_id")?,
            seller_id: payload
                .get("seller_id")
                .and_then(Value::as_str)
                .map(str::to_string),
            amount_minor,
            currency: text("currency")?,
            trade_state: text("trade_state")?,
            succeeded: true,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_jobs::{JobHandler, JobInvokeContext, JobPrincipal};
    use forge_kernel::context::{ExecutionContext, JobContext};
    use forge_module_payment_api::{
        PaymentFuture, PaymentSettlementSink, SettlementOutcome, SettlementSinkRegistry,
    };

    struct Sink;

    impl PaymentSettlementSink for Sink {
        fn source(&self) -> &str {
            "orders"
        }

        fn payment_settled<'a>(
            &'a self,
            _event: VerifiedSettlement,
        ) -> PaymentFuture<'a, SettlementOutcome> {
            Box::pin(async { Ok(SettlementOutcome::Applied) })
        }
    }

    fn payload() -> Value {
        json!({
            "tenant_id": "acme",
            "provider": "wechat",
            "event_id": "evt-1",
            "provider_trade_no": "wx-1",
            "merchant_id": "mch-1",
            "app_id": "wx-app",
            "attempt_id": "pay-1",
            "source": "orders",
            "payable_id": "o1",
            "out_trade_no": "trade-1",
            "amount_minor": 100,
            "currency": "CNY",
            "trade_state": "SUCCESS"
        })
    }

    #[tokio::test]
    async fn settlement_resolves_sink_by_source() {
        let job = PaymentSettlementJob::new(Arc::new(
            SettlementSinkRegistry::new(vec![Arc::new(Sink)]).unwrap(),
        ));
        let jc = JobContext {
            execution: ExecutionContext::new(),
            job_id: "1".into(),
            attempt: 1,
        };
        let principal = JobPrincipal::anonymous();
        let result = job
            .invoke(JobInvokeContext {
                job: &jc,
                principal: &principal,
                payload: payload(),
                tenant: forge_contracts::capability::TenantScope::Global,
                tenant_product_id: None,
            })
            .await
            .unwrap();
        assert_eq!(result["status"], "applied");
    }

    #[test]
    fn missing_amount_is_rejected() {
        let mut payload = payload();
        payload.as_object_mut().unwrap().remove("amount_minor");
        assert!(settlement_from_payload(&payload).is_err());
    }
}
