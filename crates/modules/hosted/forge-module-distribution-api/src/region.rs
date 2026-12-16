//! Regional agent assignments (ADR-032). One agent per region level and code.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::ApiError;
use crate::CommissionMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionLevel {
    Province,
    City,
    District,
}

impl RegionLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Province => "province",
            Self::City => "city",
            Self::District => "district",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "province" => Ok(Self::Province),
            "city" => Ok(Self::City),
            "district" => Ok(Self::District),
            other => Err(ApiError::Invalid(format!(
                "region level must be province|city|district, got `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegionAgent {
    pub id: String,
    pub tenant_id: String,
    pub region_level: RegionLevel,
    pub region_code: String,
    pub member_id: String,
    pub enabled: bool,
    /// Optional rate override; null inherits the tenant region default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<CommissionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bps: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cents: Option<i64>,
    pub updated_at_unix_ms: u64,
}

impl RegionAgent {
    pub fn validate(&self) -> Result<(), ApiError> {
        if self.tenant_id.trim().is_empty() {
            return Err(ApiError::Invalid("tenant_id required".into()));
        }
        if self.region_code.trim().is_empty() {
            return Err(ApiError::Invalid("region_code required".into()));
        }
        if self.member_id.trim().is_empty() {
            return Err(ApiError::Invalid("member_id required".into()));
        }
        match self.mode {
            Some(CommissionMode::Percent) if self.bps.is_none() => Err(ApiError::Invalid(
                "percent region rate needs bps".into(),
            )),
            Some(CommissionMode::Fixed) if self.cents.is_none() => {
                Err(ApiError::Invalid("fixed region rate needs cents".into()))
            }
            _ => Ok(()),
        }?;
        if let Some(bps) = self.bps {
            if !(0..=10_000).contains(&bps) {
                return Err(ApiError::Invalid("region bps must be 0..=10000".into()));
            }
        }
        if let Some(cents) = self.cents {
            if cents < 0 {
                return Err(ApiError::Invalid("region cents must be >= 0".into()));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct RegionAgentFilter {
    pub tenant_id: Option<String>,
    pub region_level: Option<RegionLevel>,
    pub region_code: Option<String>,
    pub member_id: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[async_trait]
pub trait RegionAgents: Send + Sync {
    async fn list_region_agents(
        &self,
        filter: RegionAgentFilter,
    ) -> Result<Vec<RegionAgent>, ApiError>;

    async fn upsert_region_agent(&self, agent: RegionAgent) -> Result<RegionAgent, ApiError>;

    async fn delete_region_agent(&self, tenant_id: &str, id: &str) -> Result<(), ApiError>;
}
