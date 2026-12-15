//! Member distribution network: 3-level tree with 2-tier commissions.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::ApiError;

pub const MAX_TREE_DEPTH: i32 = 3;

/// How a configured commission value is interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CommissionMode {
    #[default]
    Percent,
    Fixed,
}

impl CommissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Percent => "percent",
            Self::Fixed => "fixed",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "percent" => Ok(Self::Percent),
            "fixed" => Ok(Self::Fixed),
            other => Err(ApiError::Invalid(format!(
                "commission mode must be percent|fixed, got `{other}`"
            ))),
        }
    }
}

/// What a commission row represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommissionKind {
    Order,
    #[serde(rename = "self")]
    SelfPurchase,
    Invite,
    Region,
}

impl CommissionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::SelfPurchase => "self",
            Self::Invite => "invite",
            Self::Region => "region",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "order" => Ok(Self::Order),
            "self" => Ok(Self::SelfPurchase),
            "invite" => Ok(Self::Invite),
            "region" => Ok(Self::Region),
            other => Err(ApiError::Invalid(format!(
                "commission kind must be order|self|invite|region, got `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DistributionRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    pub enabled: bool,
    #[serde(default)]
    pub commission_mode: CommissionMode,
    pub first_bps: i32,
    pub second_bps: i32,
    #[serde(default)]
    pub first_cents: i64,
    #[serde(default)]
    pub second_cents: i64,
    #[serde(default)]
    pub self_purchase_enabled: bool,
    #[serde(default)]
    pub self_bps: i32,
    #[serde(default)]
    pub self_cents: i64,
    #[serde(default)]
    pub invite_reward_cents: i64,
    #[serde(default)]
    pub region_bps: i32,
    #[serde(default)]
    pub region_cents: i64,
    pub max_depth: i32,
    pub frozen_days: i64,
    pub min_withdraw_cents: i64,
    pub withdraw_fee_bps: i32,
    pub updated_at_unix_ms: u64,
}

impl DistributionRule {
    pub fn default_for(tenant_id: Option<String>) -> Self {
        Self {
            tenant_id,
            enabled: false,
            commission_mode: CommissionMode::Percent,
            first_bps: 1000,
            second_bps: 500,
            first_cents: 0,
            second_cents: 0,
            self_purchase_enabled: false,
            self_bps: 0,
            self_cents: 0,
            invite_reward_cents: 0,
            region_bps: 0,
            region_cents: 0,
            max_depth: MAX_TREE_DEPTH,
            frozen_days: 7,
            min_withdraw_cents: 1000,
            withdraw_fee_bps: 0,
            updated_at_unix_ms: 0,
        }
    }

    pub fn validate(&self) -> Result<(), ApiError> {
        if !(0..=10_000).contains(&self.first_bps) || !(0..=10_000).contains(&self.second_bps) {
            return Err(ApiError::Invalid("commission bps must be 0..=10000".into()));
        }
        if !(0..=10_000).contains(&self.self_bps) {
            return Err(ApiError::Invalid("self bps must be 0..=10000".into()));
        }
        if !(0..=10_000).contains(&self.region_bps) {
            return Err(ApiError::Invalid("region bps must be 0..=10000".into()));
        }
        if self.first_cents < 0
            || self.second_cents < 0
            || self.self_cents < 0
            || self.invite_reward_cents < 0
            || self.region_cents < 0
        {
            return Err(ApiError::Invalid("commission cents must be >= 0".into()));
        }
        if !(1..=MAX_TREE_DEPTH).contains(&self.max_depth) {
            return Err(ApiError::Invalid("max_depth must be 1..=3".into()));
        }
        if self.frozen_days < 0 || self.frozen_days > 365 {
            return Err(ApiError::Invalid("frozen_days must be 0..=365".into()));
        }
        if self.min_withdraw_cents < 0 {
            return Err(ApiError::Invalid("min_withdraw_cents must be >= 0".into()));
        }
        if !(0..=5_000).contains(&self.withdraw_fee_bps) {
            return Err(ApiError::Invalid(
                "withdraw_fee_bps must be 0..=5000".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Distributor {
    pub tenant_id: String,
    pub member_id: String,
    pub invite_code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inviter_id: Option<String>,
    pub depth: i32,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_id: Option<String>,
    #[serde(default)]
    pub level_manual: bool,
    #[serde(default)]
    pub level_changed_at_unix_ms: u64,
    pub joined_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DistributionAccount {
    pub tenant_id: String,
    pub member_id: String,
    pub frozen_cents: i64,
    pub available_cents: i64,
    pub withdrawn_cents: i64,
    pub version: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DistributionOverview {
    pub distributor: Distributor,
    pub account: DistributionAccount,
    pub rule: DistributionRule,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<crate::DistributionLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_level: Option<crate::DistributionLevel>,
    #[serde(default)]
    pub progress: crate::LevelProgress,
    pub direct_count: i64,
    pub team_count: i64,
    pub pending_cents: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DistributorAdminView {
    pub distributor: Distributor,
    pub account: DistributionAccount,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommissionRecord {
    pub id: String,
    pub tenant_id: String,
    pub source_module: String,
    pub source_id: String,
    pub buyer_id: String,
    pub receiver_id: String,
    pub kind: CommissionKind,
    pub tier: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commission_mode: Option<CommissionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_level: Option<String>,
    pub quantity: i64,
    pub base_cents: i64,
    pub bps: i32,
    pub amount_cents: i64,
    pub reversed_cents: i64,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sku_id: Option<String>,
    pub available_at_unix_ms: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DistributionLedgerEntry {
    pub id: String,
    pub tenant_id: String,
    pub member_id: String,
    pub kind: String,
    pub amount_cents: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commission_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Withdrawal {
    pub id: String,
    pub tenant_id: String,
    pub member_id: String,
    pub amount_cents: i64,
    pub fee_cents: i64,
    pub net_cents: i64,
    pub status: String,
    pub channel: String,
    pub account_name: String,
    pub account_no: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_ref: Option<String>,
    pub created_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct DistributorFilter {
    pub tenant_id: Option<String>,
    pub query: Option<String>,
    pub status: Option<String>,
    /// Member ids matched by a member-name search (resolved by the caller).
    pub member_ids: Vec<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct CommissionFilter {
    pub tenant_id: Option<String>,
    pub receiver_id: Option<String>,
    pub status: Option<String>,
    pub kind: Option<CommissionKind>,
    pub source_module: Option<String>,
    pub source_id_prefix: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct WithdrawalFilter {
    pub tenant_id: Option<String>,
    pub member_id: Option<String>,
    pub status: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[async_trait]
pub trait DistributionRules: Send + Sync {
    async fn rule(&self, tenant_id: &str) -> Result<DistributionRule, ApiError>;

    async fn upsert_rule(&self, rule: DistributionRule) -> Result<DistributionRule, ApiError>;

    /// Install the composed commission policy hooks (called by the host after assembly).
    fn install_hooks(&self, hooks: super::DistributionHooks) -> Result<(), ApiError>;
}

#[async_trait]
pub trait DistributorService: Send + Sync {
    async fn ensure_distributor(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Distributor, ApiError>;

    async fn bind(
        &self,
        tenant_id: &str,
        member_id: &str,
        invite_code: &str,
    ) -> Result<Distributor, ApiError>;

    async fn distributor(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Option<Distributor>, ApiError>;

    async fn overview(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<DistributionOverview, ApiError>;
}

#[async_trait]
pub trait ReferralNetwork: Send + Sync {
    async fn team(
        &self,
        tenant_id: &str,
        member_id: &str,
        depth: i32,
    ) -> Result<Vec<Distributor>, ApiError>;

    async fn distributors(
        &self,
        filter: DistributorFilter,
    ) -> Result<Vec<DistributorAdminView>, ApiError>;
}

#[async_trait]
pub trait CommissionAccrual: Send + Sync {
    /// Accrue every commission kind for one settled order in a single transaction.
    ///
    /// Lines are authoritative when present; an empty line set falls back to the
    /// whole-order base with quantity 1. Idempotent per commission unique key.
    async fn accrue_settled(
        &self,
        tenant_id: &str,
        source_module: &str,
        order: &crate::SettledOrder<'_>,
    ) -> Result<Vec<CommissionRecord>, ApiError>;

    /// Reverse order commissions for a refund.
    ///
    /// With line detail each `order_id#sku_id` group is reversed by that line's
    /// refund; without it the refund is allocated across matching rows by base.
    async fn reverse_order(
        &self,
        tenant_id: &str,
        source_module: &str,
        order_id: &str,
        refund_cents: i64,
        lines: &[crate::RefundLine],
    ) -> Result<usize, ApiError>;
}

#[async_trait]
pub trait CommissionLedger: Send + Sync {
    async fn release_due(&self, now_unix_ms: u64) -> Result<usize, ApiError>;

    async fn commissions(
        &self,
        filter: CommissionFilter,
    ) -> Result<Vec<CommissionRecord>, ApiError>;

    async fn ledger(
        &self,
        tenant_id: &str,
        member_id: &str,
    ) -> Result<Vec<DistributionLedgerEntry>, ApiError>;
}

#[async_trait]
pub trait WithdrawalService: Send + Sync {
    async fn request_withdraw(
        &self,
        tenant_id: &str,
        member_id: &str,
        amount_cents: i64,
        channel: &str,
        account_name: &str,
        account_no: &str,
    ) -> Result<Withdrawal, ApiError>;

    async fn withdrawals(&self, filter: WithdrawalFilter) -> Result<Vec<Withdrawal>, ApiError>;

    async fn decide_withdraw(
        &self,
        tenant_id: &str,
        withdrawal_id: &str,
        approve: bool,
        operator: &str,
        note: Option<&str>,
    ) -> Result<Withdrawal, ApiError>;

    async fn mark_withdraw_paid(
        &self,
        tenant_id: &str,
        withdrawal_id: &str,
        operator: &str,
        external_ref: &str,
    ) -> Result<Withdrawal, ApiError>;
}

/// Aggregate member distribution facade over rules / distributors / network /
/// accrual / ledger / withdrawals / catalog.
pub trait MemberDistributionService:
    DistributionRules
    + DistributorService
    + ReferralNetwork
    + CommissionAccrual
    + CommissionLedger
    + WithdrawalService
    + crate::CatalogRules
    + crate::LevelRules
    + crate::RegionAgents
{
}

#[derive(Clone)]
pub struct SharedMemberDistribution(pub std::sync::Arc<dyn MemberDistributionService>);
