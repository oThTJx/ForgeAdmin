use forge_jobs::{JobDefinition, JobError, JobFuture, JobHandler, JobInvokeContext};
use forge_module_payment_api::{
    PaymentAttemptId, PaymentSettlementSink, SettlementOutcome, SettlementSinkRegistry,
    VerifiedNotification, VerifiedSettlement,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub const JOB_PAYMENT_SETTLED: &str = "payment.settled";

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
            let sink: Arc<dyn PaymentSettlementSink> = self
                .sinks
                .require(&event.source)
                .map_err(|error| JobError::Message(error.to_string()))?;
            let outcome = sink
                .payment_settled(event)
                .await
                .map_err(|error| JobError::Message(error.code().to_string()))?;
            Ok(json!({
                "status": match outcome {
                    SettlementOutcome::Applied => "applied",
                    SettlementOutcome::AlreadyApplied => "already_applied",
                }
            }))
        })
    }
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
