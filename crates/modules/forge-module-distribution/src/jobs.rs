//! Distribution job consumers for mall commerce events (ADR-030/ADR-031).
//!
//! The mall publishes settled/refunded facts through the transactional outbox;
//! these jobs consume them with the trusted tenant from the job envelope. A
//! failure stays in this job/ledger and never fails a payment settlement.

use forge_contracts::capability::TenantScope;
use forge_jobs::{
    JobDefinition, JobError, JobFuture, JobHandler, JobInvokeContext,
};
use forge_module_distribution_api::{ApiError, MemberDistributionService};
use forge_module_mall_api::{
    OrderRefundedV1, OrderSettledV1, EVENT_ORDER_REFUNDED_V1, EVENT_ORDER_SETTLED_V1,
    SOURCE_MALL,
};
use serde_json::json;
use std::sync::Arc;

pub const JOB_ACCRUE_ORDER: &str = "distribution.accrue_order";
pub const JOB_REVERSE_ORDER: &str = "distribution.reverse_order";

fn tenant_of(ctx: &JobInvokeContext<'_>) -> Result<String, JobError> {
    match &ctx.tenant {
        TenantScope::Tenant(id) => Ok(id.as_str().to_string()),
        TenantScope::Global | TenantScope::SingleTenant => {
            Err(JobError::Message("distribution job requires a tenant".into()))
        }
    }
}

fn map_api(error: ApiError) -> JobError {
    JobError::Message(format!("distribution job failed: {error}"))
}

pub struct AccrueOrderJob {
    service: Arc<dyn MemberDistributionService>,
}

impl AccrueOrderJob {
    pub fn new(service: Arc<dyn MemberDistributionService>) -> Self {
        Self { service }
    }

    pub fn definition() -> JobDefinition {
        JobDefinition::new(JOB_ACCRUE_ORDER)
            .permission("distribution.manage")
            .max_attempts(8)
            .retryable(true)
    }
}

impl JobHandler for AccrueOrderJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let tenant = tenant_of(&ctx)?;
            let event: OrderSettledV1 = serde_json::from_value(ctx.payload.clone())
                .map_err(|e| JobError::Message(format!("invalid {EVENT_ORDER_SETTLED_V1}: {e}")))?;
            let records = self
                .service
                .on_paid(
                    &tenant,
                    &event.buyer_id,
                    SOURCE_MALL,
                    &event.order_id,
                    event.paid_cents,
                )
                .await
                .map_err(map_api)?;
            Ok(json!({ "accrued": records.len() }))
        })
    }
}

pub struct ReverseOrderJob {
    service: Arc<dyn MemberDistributionService>,
}

impl ReverseOrderJob {
    pub fn new(service: Arc<dyn MemberDistributionService>) -> Self {
        Self { service }
    }

    pub fn definition() -> JobDefinition {
        JobDefinition::new(JOB_REVERSE_ORDER)
            .permission("distribution.manage")
            .max_attempts(8)
            .retryable(true)
    }
}

impl JobHandler for ReverseOrderJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let tenant = tenant_of(&ctx)?;
            let event: OrderRefundedV1 = serde_json::from_value(ctx.payload.clone()).map_err(
                |e| JobError::Message(format!("invalid {EVENT_ORDER_REFUNDED_V1}: {e}")),
            )?;
            let reversed = self
                .service
                .on_refund(&tenant, SOURCE_MALL, &event.order_id, event.refund_cents)
                .await
                .map_err(map_api)?;
            Ok(json!({ "reversed": reversed }))
        })
    }
}
