//! Pending human / policy approvals for tool calls.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Pending,
    Approved,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalEntry {
    pub tool_call_id: String,
    pub decision: ApprovalDecision,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalState {
    pub entries: BTreeMap<String, ApprovalEntry>,
}

impl ApprovalState {
    pub fn pending_ids(&self) -> Vec<&str> {
        self.entries
            .values()
            .filter(|e| e.decision == ApprovalDecision::Pending)
            .map(|e| e.tool_call_id.as_str())
            .collect()
    }

    pub fn set(&mut self, entry: ApprovalEntry) {
        self.entries.insert(entry.tool_call_id.clone(), entry);
    }

    pub fn decision(&self, tool_call_id: &str) -> Option<ApprovalDecision> {
        self.entries.get(tool_call_id).map(|e| e.decision)
    }

    pub fn all_resolved(&self) -> bool {
        !self.entries.is_empty()
            && self
                .entries
                .values()
                .all(|e| e.decision != ApprovalDecision::Pending)
    }
}
