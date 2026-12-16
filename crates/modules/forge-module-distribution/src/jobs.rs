//! Distribution job consumers for mall commerce events (ADR-030/ADR-031).
//!
//! The mall publishes settled/refunded facts through the transactional outbox;
//! these jobs consume them with the trusted tenant from the job envelope. A
//! failure stays in this job/ledger and never fails a payment settlement.

use forge_contracts::capability::TenantScope;
use forge_jobs::{JobDefinition, JobError, JobFuture, JobHandler, JobInvokeContext};
use forge_module_distribution_api::{
    AccrualLine, ApiError, MemberDistributionService, RefundLine, SettledOrder,
};
use forge_module_mall_api::{
    OrderRefundedV1, OrderSettledV1, EVENT_ORDER_REFUNDED_V1, EVENT_ORDER_SETTLED_V1, SOURCE_MALL,
};
use serde_json::json;
use std::sync::Arc;

pub const JOB_ACCRUE_ORDER: &str = "distribution.accrue_order";
pub const JOB_REVERSE_ORDER: &str = "distribution.reverse_order";

fn tenant_of(ctx: &JobInvokeContext<'_>) -> Result<String, JobError> {
    match &ctx.tenant {
        TenantScope::Tenant(id) => Ok(id.as_str().to_string()),
        TenantScope::Global => Err(JobError::Message(
            "distribution job requires a tenant".into(),
        )),
    }
}

fn map_api(error: ApiError) -> JobError {
    JobError::Message(format!("distribution job failed: {error}"))
}

pub struct AccrueOrderJob {
    service: Arc<dyn MemberDistributionService>,
    feature_gate: Option<forge_admin_runtime::SharedFeatureGate>,
}

impl AccrueOrderJob {
    pub fn new(
        service: Arc<dyn MemberDistributionService>,
        feature_gate: Option<forge_admin_runtime::SharedFeatureGate>,
    ) -> Self {
        Self {
            service,
            feature_gate,
        }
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
            if let Some(gate) = &self.feature_gate {
                if !gate.enabled(&tenant, crate::MODULE_ID).await {
                    return Ok(json!({ "skipped": "feature_disabled" }));
                }
            }
            let event: OrderSettledV1 = serde_json::from_value(ctx.payload.clone())
                .map_err(|e| JobError::Message(format!("invalid {EVENT_ORDER_SETTLED_V1}: {e}")))?;
            let lines: Vec<AccrualLine> = event
                .lines
                .iter()
                .map(|line| AccrualLine {
                    product_id: line.product_id.clone(),
                    sku_id: line.sku_id.clone(),
                    quantity: line.quantity.max(1),
                    line_paid_cents: line.line_paid_cents,
                })
                .collect();
            let region =
                event
                    .region
                    .as_ref()
                    .map(|region| forge_module_distribution_api::OrderRegion {
                        province_code: region.province_code.clone(),
                        city_code: region.city_code.clone(),
                        district_code: region.district_code.clone(),
                    });
            let order = SettledOrder {
                buyer_id: &event.buyer_id,
                order_id: &event.order_id,
                paid_cents: event.paid_cents,
                lines: &lines,
                region: region.as_ref(),
            };
            let records = self
                .service
                .accrue_settled(&tenant, SOURCE_MALL, &order)
                .await
                .map_err(map_api)?;
            Ok(json!({ "accrued": records.len() }))
        })
    }
}

pub struct ReverseOrderJob {
    service: Arc<dyn MemberDistributionService>,
    feature_gate: Option<forge_admin_runtime::SharedFeatureGate>,
}

impl ReverseOrderJob {
    pub fn new(
        service: Arc<dyn MemberDistributionService>,
        feature_gate: Option<forge_admin_runtime::SharedFeatureGate>,
    ) -> Self {
        Self {
            service,
            feature_gate,
        }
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
            if let Some(gate) = &self.feature_gate {
                if !gate.enabled(&tenant, crate::MODULE_ID).await {
                    return Ok(json!({ "skipped": "feature_disabled" }));
                }
            }
            let event: OrderRefundedV1 =
                serde_json::from_value(ctx.payload.clone()).map_err(|e| {
                    JobError::Message(format!("invalid {EVENT_ORDER_REFUNDED_V1}: {e}"))
                })?;
            let lines: Vec<RefundLine> = event
                .lines
                .iter()
                .map(|line| RefundLine {
                    product_id: line.product_id.clone(),
                    sku_id: line.sku_id.clone(),
                    refund_cents: line.refund_cents,
                })
                .collect();
            let reversed = self
                .service
                .reverse_order(
                    &tenant,
                    SOURCE_MALL,
                    &event.order_id,
                    event.refund_cents,
                    &lines,
                )
                .await
                .map_err(map_api)?;
            Ok(json!({ "reversed": reversed }))
        })
    }
}
