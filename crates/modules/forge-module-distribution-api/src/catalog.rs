//! Source-scoped catalog participation / rate overrides and accrual inputs
//! (ADR-030 projections, ADR-032 policy).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::ApiError;

/// Opaque subject under a `source_module` (never a mall FK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSubjectKind {
    Product,
    Sku,
}

impl CatalogSubjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Product => "product",
            Self::Sku => "sku",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "product" => Ok(Self::Product),
            "sku" => Ok(Self::Sku),
            other => Err(ApiError::Invalid(format!(
                "catalog subject_kind must be product|sku, got `{other}`"
            ))),
        }
    }
}

/// How a catalog row interprets its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CatalogRuleMode {
    /// Follow the tenant `commission_mode`.
    #[default]
    Inherit,
    Percent,
    Fixed,
}

impl CatalogRuleMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inherit => "inherit",
            Self::Percent => "percent",
            Self::Fixed => "fixed",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "inherit" => Ok(Self::Inherit),
            "percent" => Ok(Self::Percent),
            "fixed" => Ok(Self::Fixed),
            other => Err(ApiError::Invalid(format!(
                "catalog mode must be inherit|percent|fixed, got `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DistributionCatalogRule {
    pub id: String,
    pub tenant_id: String,
    pub source_module: String,
    pub subject_kind: CatalogSubjectKind,
    pub subject_id: String,
    /// Null applies to every level; a set id targets one distributor level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_id: Option<String>,
    pub enabled: bool,
    #[serde(default)]
    pub mode: CatalogRuleMode,
    /// Nullable values inherit the next layer (level, then tenant rule).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_bps: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_bps: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_cents: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_cents: Option<i64>,
    pub updated_at_unix_ms: u64,
}

impl DistributionCatalogRule {
    pub fn validate(&self) -> Result<(), ApiError> {
        if self.tenant_id.trim().is_empty() {
            return Err(ApiError::Invalid("tenant_id required".into()));
        }
        if self.source_module.trim().is_empty() {
            return Err(ApiError::Invalid("source_module required".into()));
        }
        if self.subject_id.trim().is_empty() {
            return Err(ApiError::Invalid("subject_id required".into()));
        }
        for (label, value) in [("first_bps", self.first_bps), ("second_bps", self.second_bps)] {
            if let Some(bps) = value {
                if !(0..=10_000).contains(&bps) {
                    return Err(ApiError::Invalid(format!(
                        "{label} must be 0..=10000 when set"
                    )));
                }
            }
        }
        for (label, value) in [
            ("first_cents", self.first_cents),
            ("second_cents", self.second_cents),
        ] {
            if let Some(cents) = value {
                if cents < 0 {
                    return Err(ApiError::Invalid(format!(
                        "{label} must be >= 0 when set"
                    )));
                }
            }
        }
        match self.mode {
            CatalogRuleMode::Percent
                if self.first_bps.is_none() && self.second_bps.is_none() =>
            {
                return Err(ApiError::Invalid(
                    "percent catalog rule needs at least one bps value".into(),
                ));
            }
            CatalogRuleMode::Fixed
                if self.first_cents.is_none() && self.second_cents.is_none() =>
            {
                return Err(ApiError::Invalid(
                    "fixed catalog rule needs at least one cents value".into(),
                ));
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CatalogRuleFilter {
    pub tenant_id: Option<String>,
    pub source_module: Option<String>,
    pub subject_kind: Option<CatalogSubjectKind>,
    pub subject_id: Option<String>,
    pub level_id: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// Paid line fact used for accrual (mirrors mall `OrderLineV1` without a Cargo edge).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccrualLine {
    pub product_id: String,
    pub sku_id: String,
    pub quantity: i64,
    pub line_paid_cents: i64,
}

/// Refund line fact (optional on refund events).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefundLine {
    pub product_id: String,
    pub sku_id: String,
    pub refund_cents: i64,
}

/// Order region used by regional agents (W3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderRegion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub province_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub district_code: Option<String>,
}

/// One settled order as published by a source module.
#[derive(Debug, Clone)]
pub struct SettledOrder<'a> {
    pub buyer_id: &'a str,
    pub order_id: &'a str,
    pub paid_cents: i64,
    pub lines: &'a [AccrualLine],
    pub region: Option<&'a OrderRegion>,
}

/// Idempotent source_id for a settled / refunded order line.
pub fn line_source_id(order_id: &str, sku_id: &str) -> String {
    format!("{order_id}#{sku_id}")
}

#[async_trait]
pub trait CatalogRules: Send + Sync {
    async fn list_catalog_rules(
        &self,
        filter: CatalogRuleFilter,
    ) -> Result<Vec<DistributionCatalogRule>, ApiError>;

    async fn upsert_catalog_rule(
        &self,
        rule: DistributionCatalogRule,
    ) -> Result<DistributionCatalogRule, ApiError>;

    async fn delete_catalog_rule(
        &self,
        tenant_id: &str,
        source_module: &str,
        subject_kind: CatalogSubjectKind,
        subject_id: &str,
        level_id: Option<&str>,
    ) -> Result<(), ApiError>;

    async fn catalog_rule(
        &self,
        tenant_id: &str,
        source_module: &str,
        subject_kind: CatalogSubjectKind,
        subject_id: &str,
        level_id: Option<&str>,
    ) -> Result<Option<DistributionCatalogRule>, ApiError>;
}
