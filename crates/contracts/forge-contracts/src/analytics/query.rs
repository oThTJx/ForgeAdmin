//! Metric query / result wire shapes.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Inclusive/exclusive time window in unix seconds + profile timezone name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeRange {
    pub from_unix: i64,
    pub to_unix: i64,
    pub timezone: String,
}

impl TimeRange {
    pub fn new(from_unix: i64, to_unix: i64, timezone: impl Into<String>) -> Self {
        Self {
            from_unix,
            to_unix,
            timezone: timezone.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricQuery {
    pub metric: String,
    pub range: TimeRange,
    #[serde(default)]
    pub dimensions: Vec<String>,
    /// (field, operator, value)
    #[serde(default)]
    pub filters: Vec<(String, String, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricResult {
    pub metric: String,
    pub value: Value,
    pub row_count: u64,
    pub sql_hash: String,
}
