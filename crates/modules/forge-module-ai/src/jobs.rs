//! AI control-plane background jobs.

#[cfg(not(feature = "postgres"))]
use forge_jobs::JobDefinition;
#[cfg(feature = "postgres")]
use forge_jobs::{JobDefinition, JobFuture, JobHandler, JobInvokeContext};
#[cfg(feature = "postgres")]
use tracing::{info, warn};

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
            let today = utc_today();
            let default_through = previous_day(&today).unwrap_or(today.clone());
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

#[cfg(feature = "postgres")]
fn utc_today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    civil_from_days(secs.div_euclid(86_400))
}

#[cfg(feature = "postgres")]
fn previous_day(day: &str) -> Option<String> {
    let parts: Vec<_> = day.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i32 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let d: u32 = parts[2].parse().ok()?;
    let days = days_from_civil(y, m, d)?;
    Some(civil_from_days(days - 1))
}

#[cfg(feature = "postgres")]
fn days_from_civil(y: i32, m: u32, d: u32) -> Option<i64> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y as i64;
    let m = m as i64;
    let d = d as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let yoe_adj = if m > 2 { yoe } else { yoe - 1 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe_adj * 365 + yoe_adj / 4 - yoe_adj / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(feature = "postgres")]
fn civil_from_days(days: i64) -> String {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}
