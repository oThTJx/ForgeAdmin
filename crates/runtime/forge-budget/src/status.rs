//! Budget status projection: spend, reservation pressure, burn rate, forecast.

use serde::{Deserialize, Serialize};

use crate::policy::{BudgetPolicyRecord, BudgetScope, BudgetState, BudgetWindow};
use crate::window::{window_end_unix_ms, window_start_unix_ms};

const MS_PER_HOUR: u128 = 3_600_000;

/// Operator-facing snapshot for one policy at one instant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetStatusView {
    pub policy_id: String,
    pub name: String,
    #[serde(flatten)]
    pub scope: BudgetScope,
    pub budget_window: BudgetWindow,
    pub window_start_unix_ms: u64,
    pub window_end_unix_ms: u64,
    pub status: BudgetState,
    pub hard_stop: bool,
    pub limit_micros: u64,
    pub spent_micros: u64,
    /// Money held by in-flight reservations (still spendable pressure).
    pub reserved_micros: u64,
    pub remaining_micros: u64,
    /// `(spent + reserved) / limit` in basis points; may exceed 10_000 on soft stop.
    pub used_bps: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub burn_rate_micros_per_hour: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projected_micros: Option<u64>,
    /// Thresholds already reached by current pressure, ascending.
    pub thresholds_crossed_bps: Vec<u32>,
}

pub fn compute_status(
    policy: &BudgetPolicyRecord,
    spent_micros: u64,
    reserved_micros: u64,
    now_unix_ms: u64,
) -> BudgetStatusView {
    let start = window_start_unix_ms(policy.budget_window, now_unix_ms);
    let end = window_end_unix_ms(policy.budget_window, start);
    let pressure = spent_micros.saturating_add(reserved_micros);
    let remaining = policy.limit_micros.saturating_sub(pressure);
    let used_bps = if policy.limit_micros == 0 {
        0
    } else {
        (u128::from(pressure) * 10_000 / u128::from(policy.limit_micros)).min(u128::from(u64::MAX))
            as u64
    };

    let elapsed = now_unix_ms.saturating_sub(start);
    let (burn_rate_micros_per_hour, projected_micros) = if elapsed > 0 && spent_micros > 0 {
        let burn = (u128::from(spent_micros) * MS_PER_HOUR / u128::from(elapsed))
            .min(u128::from(u64::MAX)) as u64;
        let window_ms = u128::from(end.saturating_sub(start));
        let projected = (u128::from(spent_micros) * window_ms / u128::from(elapsed))
            .min(u128::from(u64::MAX)) as u64;
        (Some(burn), Some(projected))
    } else {
        (None, None)
    };

    let thresholds_crossed_bps = policy
        .alert_thresholds_bps
        .iter()
        .copied()
        .filter(|threshold| used_bps >= u64::from(*threshold))
        .collect();

    BudgetStatusView {
        policy_id: policy.id.clone(),
        name: policy.name.clone(),
        scope: policy.scope.clone(),
        budget_window: policy.budget_window,
        window_start_unix_ms: start,
        window_end_unix_ms: end,
        status: policy.status,
        hard_stop: policy.hard_stop,
        limit_micros: policy.limit_micros,
        spent_micros,
        reserved_micros,
        remaining_micros: remaining,
        used_bps,
        burn_rate_micros_per_hour,
        projected_micros,
        thresholds_crossed_bps,
    }
}
