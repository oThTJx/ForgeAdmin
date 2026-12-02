//! Agent-to-agent handoff descriptor.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Handoff {
    pub from_agent: String,
    pub to_agent: String,
    pub reason: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default)]
    pub metadata: BTreeMap<String, Value>,
}

impl Handoff {
    pub fn new(
        from_agent: impl Into<String>,
        to_agent: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            from_agent: from_agent.into(),
            to_agent: to_agent.into(),
            reason: reason.into(),
            payload: Value::Null,
            metadata: BTreeMap::new(),
        }
    }
}
