//! Pending human / policy approvals for tool calls.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::super::model::ToolCallKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Pending,
    Approved,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalEntry {
    pub tool_call_key: ToolCallKey,
    pub decision: ApprovalDecision,
    #[serde(default)]
    pub reason: Option<String>,
    pub requested_at_unix: u64,
    pub expires_at_unix: u64,
    #[serde(default)]
    pub decided_by_user_id: Option<String>,
    /// Frozen at request/approve time for TOCTOU revalidation.
    #[serde(default)]
    pub schema_hash: String,
    #[serde(default)]
    pub policy_hash: String,
    #[serde(default)]
    pub arguments_hash: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub decided_at_unix: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalState {
    pub entries: BTreeMap<String, ApprovalEntry>,
}

impl ApprovalState {
    pub fn pending_keys(&self) -> Vec<&ToolCallKey> {
        self.entries
            .values()
            .filter(|e| e.decision == ApprovalDecision::Pending)
            .map(|e| &e.tool_call_key)
            .collect()
    }

    pub fn set(&mut self, entry: ApprovalEntry) {
        self.entries
            .insert(entry.tool_call_key.as_str().to_string(), entry);
    }

    pub fn decision(&self, tool_call_key: &str) -> Option<ApprovalDecision> {
        self.entries.get(tool_call_key).map(|e| e.decision)
    }

    pub fn entry(&self, tool_call_key: &str) -> Option<&ApprovalEntry> {
        self.entries.get(tool_call_key)
    }

    pub fn all_resolved(&self) -> bool {
        !self.entries.is_empty()
            && self
                .entries
                .values()
                .all(|e| e.decision != ApprovalDecision::Pending)
    }
}
