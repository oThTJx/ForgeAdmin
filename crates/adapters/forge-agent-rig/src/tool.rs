//! Tool identity bridge between Rig resume and Forge ledger.

use forge_agent::{
    AgentContractError, AgentContractResult, AgentRunState, PendingToolCall, ToolSchema,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Advertised tool set recorded when a run starts / resumes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigToolBridge {
    /// tool name → schema_hash
    hashes: BTreeMap<String, String>,
}

impl RigToolBridge {
    pub fn from_tools(tools: &[ToolSchema]) -> Self {
        let mut hashes = BTreeMap::new();
        for tool in tools {
            hashes.insert(tool.name.clone(), tool.schema_hash.clone());
        }
        Self { hashes }
    }

    pub fn record_advertised(&mut self, tools: &[ToolSchema]) {
        *self = Self::from_tools(tools);
    }

    pub fn advertised(&self) -> &BTreeMap<String, String> {
        &self.hashes
    }

    /// Fail closed when a pending call's schema_hash drifts from the advertised set.
    pub fn validate_pending(&self, calls: &[PendingToolCall]) -> AgentContractResult<()> {
        for call in calls {
            let Some(expected) = self.hashes.get(&call.name) else {
                return Err(AgentContractError::Message(format!(
                    "tool_identity: unknown tool `{}`",
                    call.name
                )));
            };
            if expected != &call.schema_hash {
                return Err(AgentContractError::Message(format!(
                    "tool_identity: schema drift for `{}` (call={}, advertised={})",
                    call.name, call.schema_hash, expected
                )));
            }
        }
        Ok(())
    }

    /// On resume, re-validate the whole run's pending calls against a rebuilt ToolSet.
    pub fn validate_resume(
        &mut self,
        state: &AgentRunState,
        rebuilt_tools: &[ToolSchema],
    ) -> AgentContractResult<()> {
        self.record_advertised(rebuilt_tools);
        // Also ensure the durable advertised set matches rebuild.
        for tool in &state.tools {
            let Some(hash) = self.hashes.get(&tool.name) else {
                return Err(AgentContractError::Message(format!(
                    "tool_identity: resume missing tool `{}`",
                    tool.name
                )));
            };
            if hash != &tool.schema_hash {
                return Err(AgentContractError::Message(format!(
                    "tool_identity: resume drift for `{}`",
                    tool.name
                )));
            }
        }
        self.validate_pending(&state.pending_tool_calls)
    }

    pub fn answer_denied(call: &PendingToolCall) -> (String, String) {
        (
            call.id.clone(),
            format!("denied: tool `{}` was not approved", call.name),
        )
    }
}
