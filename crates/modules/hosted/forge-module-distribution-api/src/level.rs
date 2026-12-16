//! Distributor levels: per-level rates, self rebate, invite reward and
//! auto-grading thresholds (ADR-032).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::ApiError;
use crate::Distributor;

pub const MAX_LEVELS: i32 = 10;

/// Derived metrics used for automatic level grading.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LevelProgress {
    pub commission_cents: i64,
    pub team_sales_cents: i64,
    pub direct_invites: i64,
    pub team_size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DistributionLevel {
    pub id: String,
    pub tenant_id: String,
    pub name: String,
    /// 1..=10, unique per tenant; higher ranks outrank lower ones.
    pub rank: i32,
    pub enabled: bool,
    /// The floor level new distributors join; exactly one enabled default per tenant.
    pub is_default: bool,
    /// Nullable overlap fields inherit the tenant rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_bps: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_bps: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_cents: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_cents: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_bps: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_cents: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite_reward_cents: Option<i64>,
    /// Nullable thresholds; every non-null value must hold to reach this level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_commission_cents: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_team_sales_cents: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_direct_invites: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_team_size: Option<i32>,
    pub updated_at_unix_ms: u64,
}

impl DistributionLevel {
    pub fn has_threshold(&self) -> bool {
        self.min_commission_cents.is_some()
            || self.min_team_sales_cents.is_some()
            || self.min_direct_invites.is_some()
            || self.min_team_size.is_some()
    }

    pub fn validate(&self) -> Result<(), ApiError> {
        if self.tenant_id.trim().is_empty() {
            return Err(ApiError::Invalid("tenant_id required".into()));
        }
        if self.name.trim().is_empty() {
            return Err(ApiError::Invalid("level name required".into()));
        }
        if !(1..=MAX_LEVELS).contains(&self.rank) {
            return Err(ApiError::Invalid(format!(
                "level rank must be 1..={MAX_LEVELS}"
            )));
        }
        for (label, value) in [
            ("first_bps", self.first_bps),
            ("second_bps", self.second_bps),
            ("self_bps", self.self_bps),
        ] {
            if let Some(bps) = value {
                if !(0..=10_000).contains(&bps) {
                    return Err(ApiError::Invalid(format!("{label} must be 0..=10000")));
                }
            }
        }
        for (label, value) in [
            ("first_cents", self.first_cents),
            ("second_cents", self.second_cents),
            ("self_cents", self.self_cents),
            ("invite_reward_cents", self.invite_reward_cents),
            ("min_commission_cents", self.min_commission_cents),
            ("min_team_sales_cents", self.min_team_sales_cents),
        ] {
            if let Some(cents) = value {
                if cents < 0 {
                    return Err(ApiError::Invalid(format!("{label} must be >= 0")));
                }
            }
        }
        for (label, value) in [
            ("min_direct_invites", self.min_direct_invites),
            ("min_team_size", self.min_team_size),
        ] {
            if let Some(count) = value {
                if count < 0 {
                    return Err(ApiError::Invalid(format!("{label} must be >= 0")));
                }
            }
        }
        if self.is_default && self.has_threshold() {
            return Err(ApiError::Invalid(
                "the default level cannot carry upgrade thresholds".into(),
            ));
        }
        if !self.is_default && self.enabled && !self.has_threshold() {
            return Err(ApiError::Invalid(
                "a non-default enabled level needs at least one threshold".into(),
            ));
        }
        Ok(())
    }
}

#[async_trait]
pub trait LevelRules: Send + Sync {
    async fn list_levels(&self, tenant_id: &str) -> Result<Vec<DistributionLevel>, ApiError>;

    async fn upsert_level(
        &self,
        level: DistributionLevel,
    ) -> Result<DistributionLevel, ApiError>;

    /// Deleting the default level or a level in use is rejected.
    async fn delete_level(&self, tenant_id: &str, level_id: &str) -> Result<(), ApiError>;

    /// Manual assignment by an operator; locks the member out of auto grading.
    async fn set_member_level(
        &self,
        tenant_id: &str,
        member_id: &str,
        level_id: Option<&str>,
    ) -> Result<Distributor, ApiError>;

    /// Clears the manual lock and returns the member to the default level.
    async fn clear_manual_level(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError>;

    /// Re-evaluates the member against the configured thresholds (skipped when
    /// the member is manually locked) and persists any level change.
    async fn evaluate_member(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(rank: i32, is_default: bool) -> DistributionLevel {
        DistributionLevel {
            id: format!("l{rank}"),
            tenant_id: "t1".into(),
            name: format!("L{rank}"),
            rank,
            enabled: true,
            is_default,
            first_bps: Some(500),
            second_bps: Some(300),
            first_cents: None,
            second_cents: None,
            self_bps: None,
            self_cents: None,
            invite_reward_cents: None,
            min_commission_cents: None,
            min_team_sales_cents: None,
            min_direct_invites: None,
            min_team_size: None,
            updated_at_unix_ms: 0,
        }
    }

    #[test]
    fn non_default_level_requires_threshold() {
        assert!(level(2, false).validate().is_err());
        let mut with_threshold = level(2, false);
        with_threshold.min_direct_invites = Some(3);
        assert!(with_threshold.validate().is_ok());
    }

    #[test]
    fn default_level_cannot_carry_thresholds() {
        let mut row = level(1, true);
        row.min_direct_invites = Some(1);
        assert!(row.validate().is_err());
    }

    #[test]
    fn rank_and_bps_are_validated() {
        let mut row = level(0, true);
        assert!(row.validate().is_err());
        row.rank = 1;
        row.first_bps = Some(10_001);
        assert!(row.validate().is_err());
    }
}
