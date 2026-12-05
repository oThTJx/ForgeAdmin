//! MetricContribution + MetricHandler (Module-owned).

use std::sync::Arc;

use forge_contracts::analytics::{
    AnalyticsError, AnalyticsResult, MetricDescriptor, MetricQuery, MetricResult,
};
use forge_kernel::core::ModuleContext;

/// Handler that answers a MetricQuery for one or more descriptors.
pub trait MetricHandler: Send + Sync {
    fn query(&self, ctx: &ModuleContext, req: MetricQuery) -> AnalyticsResult<MetricResult>;
}

#[derive(Clone)]
pub struct MetricBatch {
    pub metrics: Vec<MetricDescriptor>,
    pub handler: Arc<dyn MetricHandler>,
}

/// Module contribution: one or more descriptor/handler batches.
#[derive(Clone, Default)]
pub struct MetricContribution {
    pub batches: Vec<MetricBatch>,
}

impl MetricContribution {
    pub fn new(metrics: Vec<MetricDescriptor>, handler: Arc<dyn MetricHandler>) -> Self {
        Self {
            batches: vec![MetricBatch { metrics, handler }],
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.batches.extend(other.batches);
    }

    pub fn descriptors(&self) -> Vec<&MetricDescriptor> {
        self.batches
            .iter()
            .flat_map(|b| b.metrics.iter())
            .collect()
    }

    pub fn into_batches(self) -> Vec<MetricBatch> {
        self.batches
    }
}

impl std::fmt::Debug for MetricContribution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<_> = self.descriptors().iter().map(|d| d.id.as_str()).collect();
        f.debug_struct("MetricContribution")
            .field("metric_ids", &ids)
            .finish()
    }
}

/// Deny-by-default: principal must carry each required permission as attr `perm=1`.
pub fn authorize_metric(ctx: &ModuleContext, desc: &MetricDescriptor) -> AnalyticsResult<()> {
    if desc.policy.permissions.is_empty() {
        return Ok(());
    }
    for perm in &desc.policy.permissions {
        let allowed = ctx.identity.attrs.get(perm).is_some_and(|v| v == "1")
            || ctx
                .identity
                .attrs
                .get("analytics_all")
                .is_some_and(|v| v == "1");
        if !allowed {
            return Err(AnalyticsError::Forbidden);
        }
    }
    Ok(())
}
