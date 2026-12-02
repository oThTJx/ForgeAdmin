//! Map documented Rig `AgentRun` step shapes onto Forge `AgentRunState`.

use forge_agent::{
    AgentContractError, AgentContractResult, AgentMessage, AgentRunState, AgentRunStatus,
    AgentStep, PendingToolCall, TokenUsage, ToolSchema,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Opaque Rig-format envelope (no provider clients). Format mirrors Rig RUN_FORMAT.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigAgentRun {
    pub format_version: u32,
    pub run_id: String,
    pub prompt: String,
    pub turn: u32,
    pub max_turns: u32,
    pub history: Vec<RigMessage>,
    pub pending_tool_calls: Vec<RigToolCall>,
    pub status: RigRunStatus,
    pub usage_tokens: u64,
    pub cancelled: bool,
    #[serde(default)]
    pub tools: Vec<ToolSchema>,
    #[serde(default)]
    pub entries: Vec<RigEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigRunStatus {
    ReadyForModel,
    AwaitingTools,
    AwaitingApproval,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigMessage {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigToolCall {
    pub id: String,
    pub name: String,
    pub arguments_json: String,
    #[serde(default)]
    pub schema_hash: String,
    #[serde(default)]
    pub requires_approval: bool,
}

impl RigToolCall {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        arguments_json: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            arguments_json: arguments_json.into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigEntry {
    pub kind: String,
    pub turn: u32,
    pub value: Value,
}

/// Bidirectional mapping helpers between Rig DTOs and Forge run state.
pub struct RigRunMapping;

impl RigRunMapping {
    pub const RIG_FORMAT: u32 = 2;

    pub fn forge_step_from_rig(run: &RigAgentRun) -> AgentStep {
        if run.cancelled || run.status == RigRunStatus::Cancelled {
            return AgentStep::Cancelled;
        }
        match run.status {
            RigRunStatus::ReadyForModel => AgentStep::CallModel {
                request: forge_agent::ModelRequest {
                    run_id: run.run_id.clone(),
                    turn: run.turn.saturating_add(1),
                    system: None,
                    messages: run.history.iter().map(to_forge_message).collect(),
                    tools: run.tools.clone(),
                    metadata: Value::Object(Default::default()),
                },
            },
            RigRunStatus::AwaitingTools => AgentStep::CallTools {
                calls: run.pending_tool_calls.iter().map(to_forge_call).collect(),
            },
            RigRunStatus::AwaitingApproval => AgentStep::AwaitApproval {
                calls: run.pending_tool_calls.iter().map(to_forge_call).collect(),
            },
            RigRunStatus::Done => AgentStep::Done {
                output: run
                    .history
                    .iter()
                    .rev()
                    .find(|m| m.role == "assistant")
                    .map(|m| m.content.clone())
                    .unwrap_or_default(),
            },
            RigRunStatus::Failed => AgentStep::Failed {
                message: "rig_failed".into(),
            },
            RigRunStatus::Cancelled => AgentStep::Cancelled,
        }
    }

    pub fn from_forge(state: &AgentRunState) -> RigAgentRun {
        let status = match state.status {
            AgentRunStatus::AwaitingModel | AgentRunStatus::Running => RigRunStatus::ReadyForModel,
            AgentRunStatus::AwaitingTools => RigRunStatus::AwaitingTools,
            AgentRunStatus::AwaitingApproval => RigRunStatus::AwaitingApproval,
            AgentRunStatus::Done => RigRunStatus::Done,
            AgentRunStatus::Failed => RigRunStatus::Failed,
            AgentRunStatus::Cancelled => RigRunStatus::Cancelled,
        };
        RigAgentRun {
            format_version: Self::RIG_FORMAT,
            run_id: state.run_id.clone(),
            prompt: state.input.clone(),
            turn: state.turn,
            max_turns: 64,
            history: state.messages.iter().map(to_rig_message).collect(),
            pending_tool_calls: state.pending_tool_calls.iter().map(to_rig_call).collect(),
            status,
            usage_tokens: state.usage.total(),
            cancelled: state.status == AgentRunStatus::Cancelled,
            tools: state.tools.clone(),
            entries: Vec::new(),
        }
    }

    pub fn into_forge(
        run: &RigAgentRun,
        conversation_id: impl Into<String>,
    ) -> AgentContractResult<AgentRunState> {
        if run.format_version != Self::RIG_FORMAT {
            return Err(AgentContractError::UnknownFormatVersion(run.format_version));
        }
        let mut state = AgentRunState::new(
            run.run_id.clone(),
            conversation_id,
            run.prompt.clone(),
            run.tools.clone(),
        );
        // Rebuild from history instead of the fresh constructor queue.
        state.messages = run.history.iter().map(to_forge_message).collect();
        if state.messages.is_empty() {
            state.messages.push(AgentMessage::user(run.prompt.clone()));
        }
        state.turn = run.turn;
        state.usage = TokenUsage {
            input_tokens: run.usage_tokens,
            output_tokens: 0,
        };
        state.pending_tool_calls = run.pending_tool_calls.iter().map(to_forge_call).collect();
        state.pending_model_call = None;
        state.status = match run.status {
            RigRunStatus::ReadyForModel => {
                state.queue_model_for_mapping();
                AgentRunStatus::AwaitingModel
            }
            RigRunStatus::AwaitingTools => AgentRunStatus::AwaitingTools,
            RigRunStatus::AwaitingApproval => AgentRunStatus::AwaitingApproval,
            RigRunStatus::Done => {
                state.last_output = state
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == "assistant")
                    .map(|m| m.content.clone());
                AgentRunStatus::Done
            }
            RigRunStatus::Failed => AgentRunStatus::Failed,
            RigRunStatus::Cancelled => AgentRunStatus::Cancelled,
        };
        if run.cancelled {
            state.cancel();
        }
        Ok(state)
    }
}

trait QueueModel {
    fn queue_model_for_mapping(&mut self);
}

impl QueueModel for AgentRunState {
    fn queue_model_for_mapping(&mut self) {
        // Re-use public transition: clear tools and apply empty model path via status.
        self.pending_model_call = Some(forge_agent::ModelRequest {
            run_id: self.run_id.clone(),
            turn: self.turn.saturating_add(1),
            system: None,
            messages: self.messages.clone(),
            tools: self.tools.clone(),
            metadata: Value::Object(Default::default()),
        });
        self.status = AgentRunStatus::AwaitingModel;
    }
}

fn to_forge_message(m: &RigMessage) -> AgentMessage {
    AgentMessage {
        role: m.role.clone(),
        content: m.content.clone(),
        name: m.name.clone(),
        tool_call_id: m.tool_call_id.clone(),
    }
}

fn to_rig_message(m: &AgentMessage) -> RigMessage {
    RigMessage {
        role: m.role.clone(),
        content: m.content.clone(),
        name: m.name.clone(),
        tool_call_id: m.tool_call_id.clone(),
    }
}

fn to_forge_call(c: &RigToolCall) -> PendingToolCall {
    let arguments = serde_json::from_str(&c.arguments_json).unwrap_or(Value::Null);
    PendingToolCall {
        id: c.id.clone(),
        name: c.name.clone(),
        arguments,
        schema_hash: c.schema_hash.clone(),
        requires_approval: c.requires_approval,
    }
}

fn to_rig_call(c: &PendingToolCall) -> RigToolCall {
    RigToolCall {
        id: c.id.clone(),
        name: c.name.clone(),
        arguments_json: serde_json::to_string(&c.arguments).unwrap_or_else(|_| "{}".into()),
        schema_hash: c.schema_hash.clone(),
        requires_approval: c.requires_approval,
    }
}
