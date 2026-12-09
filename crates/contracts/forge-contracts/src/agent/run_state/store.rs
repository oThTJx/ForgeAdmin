//! Durable Agent run store contract (versioned + fenced).

use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::error::AgentContractResult;
use super::super::model::{AgentApprovalPolicy, ModelRequest, ToolCallKey, ToolOrigin};
use super::AgentRunState;

pub type VersionedStoreFuture<'a, T> =
    Pin<Box<dyn Future<Output = AgentContractResult<T>> + Send + 'a>>;

/// Backward-compatible alias used by existing adapters during cutover.
pub type AgentStoreFuture<'a, T> = VersionedStoreFuture<'a, T>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRunClaim {
    pub run_id: String,
    pub version: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FencingToken(pub u64);

impl FencingToken {
    pub fn new(token: u64) -> Self {
        Self(token)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectStatus {
    Pending,
    InFlight,
    Succeeded,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentEffect {
    CallModel(ModelRequest),
    ExecuteTool {
        tool_call_key: ToolCallKey,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingEffect {
    pub effect_id: String,
    pub run_id: String,
    pub scope_key: String,
    pub transition_version: u64,
    pub sequence: u64,
    pub effect: AgentEffect,
    pub status: EffectStatus,
    pub attempts: u32,
}

/// Stream/event payloads persisted with a versioned save.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum AgentStreamEvent {
    MessageStarted {
        attempt_id: String,
    },
    TextDelta {
        attempt_id: String,
        text: String,
    },
    MessageInterrupted {
        attempt_id: String,
    },
    MessageRestarted {
        attempt_id: String,
    },
    MessageCompleted {
        attempt_id: String,
    },
    ToolCallStarted {
        tool_call_key: ToolCallKey,
        tool: ToolOrigin,
    },
    ToolResult {
        tool_call_key: ToolCallKey,
        output: Value,
    },
    ApprovalRequired {
        tool_call_key: ToolCallKey,
        origin: ToolOrigin,
        approval: AgentApprovalPolicy,
        arguments_preview: Value,
        expires_at_unix: u64,
    },
    ApprovalDecided {
        tool_call_key: ToolCallKey,
        approved: bool,
        decided_by_user_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelAttempt {
    pub run_id: String,
    pub turn: u32,
    pub attempt_id: String,
    pub status: ModelAttemptStatus,
    pub started_at_unix: u64,
    pub finished_at_unix: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelAttemptStatus {
    InFlight,
    Completed,
    Interrupted,
    Failed,
}

/// Persist and load versioned [`AgentRunState`] envelopes.
///
/// Old `save`/`load`/`delete` methods are removed; adapters must implement the
/// versioned/fenced surface.
pub trait AgentRunStore: Send + Sync {
    fn load_versioned<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Option<(AgentRunClaim, AgentRunState)>>;

    fn save_versioned<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim>;

    fn save_versioned_with_events<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
        events: Vec<AgentStreamEvent>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim>;

    fn save_fenced<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: u64,
        fencing: FencingToken,
        events: Vec<AgentStreamEvent>,
        effects: Vec<PendingEffect>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim>;

    fn delete<'a>(&'a self, run_id: &'a str) -> VersionedStoreFuture<'a, ()>;
}

pub trait ModelAttemptStore: Send + Sync {
    fn begin_attempt<'a>(&'a self, attempt: ModelAttempt) -> VersionedStoreFuture<'a, ()>;

    fn finish_attempt<'a>(
        &'a self,
        run_id: &'a str,
        attempt_id: &'a str,
        status: ModelAttemptStatus,
        finished_at_unix: u64,
    ) -> VersionedStoreFuture<'a, ()>;

    fn mark_interrupted<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Vec<String>>;
}
