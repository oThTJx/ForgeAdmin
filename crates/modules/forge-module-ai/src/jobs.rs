//! AI control-plane background jobs.

#[cfg(not(feature = "postgres"))]
use forge_jobs::JobDefinition;
#[cfg(feature = "postgres")]
use forge_jobs::{JobDefinition, JobFuture, JobHandler, JobInvokeContext};
#[cfg(feature = "postgres")]
use tracing::{info, warn};

#[cfg(feature = "postgres")]
use crate::day::{previous_utc_day, utc_today_yyyy_mm_dd};
#[cfg(feature = "postgres")]
use crate::store::ControlPlaneStore;

pub const USAGE_ROLLUP_JOB: &str = "ai.usage_rollup";

pub fn usage_rollup_definition() -> JobDefinition {
    JobDefinition::new(USAGE_ROLLUP_JOB)
        .permission("ai.usage.read")
        .max_attempts(3)
        .retryable(true)
}

#[cfg(feature = "postgres")]
pub struct UsageRollupJob {
    store: ControlPlaneStore,
}

#[cfg(feature = "postgres")]
impl UsageRollupJob {
    pub fn new(store: ControlPlaneStore) -> Self {
        Self { store }
    }
}

#[cfg(feature = "postgres")]
impl JobHandler for UsageRollupJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let today = utc_today_yyyy_mm_dd();
            let default_through = previous_utc_day(&today).unwrap_or_else(|| today.clone());
            let through = ctx
                .payload
                .get("through_day")
                .and_then(|v| v.as_str())
                .unwrap_or(default_through.as_str());
            match self.store.rollup_usage_daily(through).await {
                Ok(rows) => {
                    info!(through_day = %through, rows_affected = rows, "ai.usage_rollup completed");
                    Ok(serde_json::json!({
                        "through_day": through,
                        "rows_affected": rows,
                    }))
                }
                Err(err) => {
                    warn!(error = %err.message(), through_day = %through, "ai.usage_rollup failed");
                    Err(forge_jobs::JobError::Message(err.message().to_string()))
                }
            }
        })
    }
}
