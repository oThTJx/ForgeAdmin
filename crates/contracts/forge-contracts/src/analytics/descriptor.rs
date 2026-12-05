//! MetricDescriptor and related metadata.

use serde::{Deserialize, Serialize};

use crate::capability::CapabilityPolicy;

/// Localized label for metrics / dimensions (analytics wire shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalizedText {
    pub default: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zh_cn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub en_us: Option<String>,
}

impl LocalizedText {
    pub fn new(default: impl Into<String>) -> Self {
        Self {
            default: default.into(),
            zh_cn: None,
            en_us: None,
        }
    }

    pub fn with_zh_cn(mut self, zh: impl Into<String>) -> Self {
        self.zh_cn = Some(zh.into());
        self
    }

    pub fn with_en_us(mut self, en: impl Into<String>) -> Self {
        self.en_us = Some(en.into());
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricUnit {
    Count,
    Money,
    Ratio,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MetricAgg {
    Count,
    Sum { field: String },
    Avg { field: String },
}

impl MetricAgg {
    pub fn sum(field: impl Into<String>) -> Self {
        Self::Sum {
            field: field.into(),
        }
    }

    pub fn avg(field: impl Into<String>) -> Self {
        Self::Avg {
            field: field.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DimensionDescriptor {
    pub key: String,
    pub label: LocalizedText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterDescriptor {
    pub key: String,
    pub operators: Vec<String>,
}

/// Governed metric definition owned by a Module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricDescriptor {
    pub id: String,
    pub title: LocalizedText,
    #[serde(default)]
    pub synonyms: Vec<String>,
    pub unit: MetricUnit,
    pub aggregation: MetricAgg,
    pub time_field: String,
    /// Physical / logical source table for compilation (not emitted to the model as SQL).
    pub source: String,
    #[serde(default)]
    pub dimensions: Vec<DimensionDescriptor>,
    #[serde(default)]
    pub filters: Vec<FilterDescriptor>,
    pub policy: CapabilityPolicy,
}

impl MetricDescriptor {
    pub fn count(
        id: impl Into<String>,
        title: LocalizedText,
        source: impl Into<String>,
        time_field: impl Into<String>,
        policy: CapabilityPolicy,
    ) -> Self {
        Self {
            id: id.into(),
            title,
            synonyms: Vec::new(),
            unit: MetricUnit::Count,
            aggregation: MetricAgg::Count,
            time_field: time_field.into(),
            source: source.into(),
            dimensions: Vec::new(),
            filters: Vec::new(),
            policy,
        }
    }
}
