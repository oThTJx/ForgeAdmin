//! Crash-safe tool execution claims (Forge-owned; not provided by Rig).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use super::super::error::{AgentContractError, AgentContractResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolExecutionStatus {
    Prepared,
    InFlight,
    Succeeded,
    Failed,
    Unknown,
    Reconciled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolExecutionRecord {
    pub tool_call_id: String,
    pub tool_name: String,
    pub arguments_hash: String,
    pub status: ToolExecutionStatus,
    pub attempt: u32,
    #[serde(default)]
    pub result_or_error: Option<Value>,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolExecutionLedger {
    pub records: BTreeMap<String, ToolExecutionRecord>,
}

impl ToolExecutionLedger {
    pub fn prepare(
        &mut self,
        tool_call_id: impl Into<String>,
        tool_name: impl Into<String>,
        arguments_hash: impl Into<String>,
    ) -> AgentContractResult<()> {
        let tool_call_id = tool_call_id.into();
        if self.records.contains_key(&tool_call_id) {
            return Err(AgentContractError::ToolLedger(format!(
                "duplicate prepare for {tool_call_id}"
            )));
        }
        self.records.insert(
            tool_call_id.clone(),
            ToolExecutionRecord {
                tool_call_id,
                tool_name: tool_name.into(),
                arguments_hash: arguments_hash.into(),
                status: ToolExecutionStatus::Prepared,
                attempt: 0,
                result_or_error: None,
                started_at: None,
                finished_at: None,
            },
        );
        Ok(())
    }

    pub fn mark_inflight(&mut self, tool_call_id: &str) -> AgentContractResult<()> {
        let rec = self
            .records
            .get_mut(tool_call_id)
            .ok_or_else(|| AgentContractError::ToolLedger(format!("missing {tool_call_id}")))?;
        match rec.status {
            ToolExecutionStatus::Prepared | ToolExecutionStatus::Unknown => {
                rec.status = ToolExecutionStatus::InFlight;
                rec.attempt = rec.attempt.saturating_add(1);
                Ok(())
            }
            ToolExecutionStatus::Succeeded | ToolExecutionStatus::Reconciled => {
                Err(AgentContractError::ToolLedger(format!(
                    "refusing to replay succeeded {tool_call_id}"
                )))
            }
            other => Err(AgentContractError::ToolLedger(format!(
                "cannot mark inflight from {other:?}"
            ))),
        }
    }

    pub fn mark_succeeded(&mut self, tool_call_id: &str, result: Value) -> AgentContractResult<()> {
        let rec = self
            .records
            .get_mut(tool_call_id)
            .ok_or_else(|| AgentContractError::ToolLedger(format!("missing {tool_call_id}")))?;
        if rec.status == ToolExecutionStatus::Succeeded {
            return Err(AgentContractError::ToolLedger(format!(
                "already succeeded {tool_call_id}"
            )));
        }
        rec.status = ToolExecutionStatus::Succeeded;
        rec.result_or_error = Some(result);
        Ok(())
    }

    pub fn mark_failed(
        &mut self,
        tool_call_id: &str,
        error: impl Into<String>,
    ) -> AgentContractResult<()> {
        let rec = self
            .records
            .get_mut(tool_call_id)
            .ok_or_else(|| AgentContractError::ToolLedger(format!("missing {tool_call_id}")))?;
        rec.status = ToolExecutionStatus::Failed;
        rec.result_or_error = Some(Value::String(error.into()));
        Ok(())
    }

    pub fn mark_unknown(&mut self, tool_call_id: &str) -> AgentContractResult<()> {
        let rec = self
            .records
            .get_mut(tool_call_id)
            .ok_or_else(|| AgentContractError::ToolLedger(format!("missing {tool_call_id}")))?;
        rec.status = ToolExecutionStatus::Unknown;
        Ok(())
    }

    pub fn mark_reconciled(
        &mut self,
        tool_call_id: &str,
        result: Value,
    ) -> AgentContractResult<()> {
        let rec = self
            .records
            .get_mut(tool_call_id)
            .ok_or_else(|| AgentContractError::ToolLedger(format!("missing {tool_call_id}")))?;
        rec.status = ToolExecutionStatus::Reconciled;
        rec.result_or_error = Some(result);
        Ok(())
    }

    /// After a crash, InFlight claims become Unknown (fail closed for non-idempotent tools).
    pub fn recover_crash(&mut self) {
        for rec in self.records.values_mut() {
            if rec.status == ToolExecutionStatus::InFlight {
                rec.status = ToolExecutionStatus::Unknown;
            }
        }
    }

    pub fn get(&self, tool_call_id: &str) -> Option<&ToolExecutionRecord> {
        self.records.get(tool_call_id)
    }
}
