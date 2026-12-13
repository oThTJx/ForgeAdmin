//! Typed AI Admin overview payload (no ad-hoc `serde_json::Value` body).

use forge_model::EffectiveRouteRow;
use serde::Serialize;

use crate::admin_types::AiUsageSource;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CostWindow {
    pub from_day: String,
    pub to_day: String,
    pub invocations: u64,
    pub errors: u64,
    pub error_bps: u64,
    pub cost_micros: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub media_units: u64,
    pub source: AiUsageSource,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CostWindows {
    pub today: CostWindow,
    pub d7: CostWindow,
    pub d30: CostWindow,
    pub mtd: CostWindow,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BudgetWindowRow {
    pub policy_id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy_route: Option<String>,
    pub budget_micros: u64,
    pub spent_micros: u64,
    pub reserved_micros: u64,
    pub remaining_micros: u64,
    pub used_bps: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alert_threshold_bps: Option<i32>,
    pub alert_hit: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiOverviewResponse {
    pub control_plane_version: u64,
    pub connections: usize,
    pub credentials: usize,
    pub deployments: usize,
    pub routes: usize,
    pub prompts: usize,
    pub rate_limit_policies: usize,
    pub budget_policies: usize,
    pub effective_routes: Vec<EffectiveRouteRow>,
    pub effective_ready: usize,
    pub effective_blocked: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_windows: Option<Vec<BudgetWindowRow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_windows: Option<CostWindows>,
}
