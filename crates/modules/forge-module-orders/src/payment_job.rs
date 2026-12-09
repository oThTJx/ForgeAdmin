//! Consume `payment.settled` jobs → mark matching order `paid` (idempotent).

use crate::lifecycle::mark_paid_from_payment;
use forge_data::Executor;
use forge_jobs::{JobError, JobFuture, JobHandler, JobInvokeContext};
use std::sync::Arc;

pub const JOB_PAYMENT_SETTLED: &str = "payment.settled";

pub struct MarkOrderPaidJob {
    db: Arc<dyn Executor>,
}

impl MarkOrderPaidJob {
    pub fn new(db: Arc<dyn Executor>) -> Self {
        Self { db }
    }
}

fn order_id_from_payload(payload: &serde_json::Value) -> Result<String, JobError> {
    if payload.get("source").and_then(|v| v.as_str()) != Some("orders") {
        return Err(JobError::Message(
            "payment.settled not owned by orders".into(),
        ));
    }
    payload
        .get("payable_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| JobError::Message("payment.settled missing payable_id".into()))
}

fn tenant_id_from_payload(payload: &serde_json::Value) -> Result<String, JobError> {
    payload
        .get("tenant_id")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| JobError::Message("payment.settled missing tenant_id".into()))
}

impl JobHandler for MarkOrderPaidJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let order_id = order_id_from_payload(&ctx.payload)?;
            let tenant_id = tenant_id_from_payload(&ctx.payload)?;
            let updated = mark_paid_from_payment(self.db.as_ref(), &tenant_id, &order_id)
                .await
                .map_err(JobError::Message)?;

            tracing::info!(
                target: "forge.orders",
                order_id = %order_id,
                rows = updated,
                "payment.settled applied"
            );
            Ok(serde_json::json!({
                "order_id": order_id,
                "updated": updated,
                "status": if updated > 0 { "paid" } else { "unchanged" },
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_jobs::JobPrincipal;
    use forge_kernel::context::{ExecutionContext, JobContext};
    use serde_json::json;

    #[test]
    fn parses_only_the_orders_payable_id() {
        let payload = json!({
            "source": "orders",
            "payable_id": "o1",
            "tenant_id": "acme"
        });
        assert_eq!(order_id_from_payload(&payload).unwrap(), "o1");
        assert_eq!(tenant_id_from_payload(&payload).unwrap(), "acme");
        assert!(order_id_from_payload(&json!({ "out_trade_no": "trade-1" })).is_err());
        assert!(order_id_from_payload(&json!({ "event_id": "e1" })).is_err());
    }

    #[tokio::test]
    async fn missing_order_is_unchanged() {
        use forge_data::{DataResult, ExecutionResult, MemoryDatabase, Row, Statement};
        use std::future::Future;
        use std::pin::Pin;

        struct EmptyExec;
        impl Executor for EmptyExec {
            fn execute<'a>(
                &'a self,
                _statement: Statement,
            ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>>
            {
                Box::pin(async { Ok(ExecutionResult { rows_affected: 0 }) })
            }
            fn fetch_one<'a>(
                &'a self,
                _statement: Statement,
            ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
                Box::pin(async { Ok(None) })
            }
            fn fetch_all<'a>(
                &'a self,
                _statement: Statement,
            ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
                Box::pin(async { Ok(vec![]) })
            }
        }

        let _ = MemoryDatabase::new();
        let db: Arc<dyn Executor> = Arc::new(EmptyExec);
        let job = MarkOrderPaidJob::new(db);
        let jc = JobContext {
            execution: ExecutionContext::new(),
            job_id: "1".into(),
            attempt: 1,
        };
        let principal = JobPrincipal::anonymous();
        let out = job
            .invoke(JobInvokeContext {
                job: &jc,
                principal: &principal,
                payload: json!({
                    "source": "orders",
                    "payable_id": "missing",
                    "tenant_id": "acme"
                }),
            })
            .await
            .unwrap();
        assert_eq!(out["updated"], 0);
    }
}
