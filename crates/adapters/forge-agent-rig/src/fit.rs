//! Rig fit report (Plan 05 Task 5).

use serde::{Deserialize, Serialize};

/// Named adoption path after the fit spike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FitDecision {
    /// Rig state is the implementation source of truth.
    AdoptRig,
    /// Rig drives the model/tool loop; Forge owns durable claims separately.
    WrapRigWithLedger,
    /// Rig cannot supply required run-state semantics.
    RejectRig,
}

/// Capability matrix for Rig ↔ Forge Agent contracts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigFitReport {
    pub run_state_mappable: bool,
    pub approval_mappable: bool,
    pub streaming_mappable: bool,
    pub tracing_mappable: bool,
    pub blockers: Vec<String>,
    pub decision: FitDecision,
}

/// Documented Rig surface used by the spike (no live Rig dependency).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RigCapability {
    /// `rig::run::AgentRun` + `AgentRunStep::{CallModel,CallTools,Done}`.
    SerializableRunState,
    /// Persist `AgentRun` mid-`CallTools`, resume with `agent.resume(run)`.
    DurableApprovalPause,
    /// `AgentHook::on_dispatch` → proceed / skip / stop / rewrite.
    InlineApprovalHook,
    /// `agent.prompt(..).stream()` text / tool / final events.
    StreamingRunner,
    /// Rig telemetry + host OTel bridge (content redaction is Forge-owned).
    TraceHooks,
    /// Token/turn usage on `PromptResponse` / run entries.
    UsageReporting,
    /// `DispatchAction::stop` / `PromptError::Cancelled` with history.
    Cancellation,
    /// Native `Prepared | InFlight | Succeeded | Failed | Unknown` tool ledger.
    ToolExecutionLedger,
}

impl RigCapability {
    pub const ALL: [RigCapability; 8] = [
        Self::SerializableRunState,
        Self::DurableApprovalPause,
        Self::InlineApprovalHook,
        Self::StreamingRunner,
        Self::TraceHooks,
        Self::UsageReporting,
        Self::Cancellation,
        Self::ToolExecutionLedger,
    ];

    pub fn supported(self) -> bool {
        !matches!(self, Self::ToolExecutionLedger)
    }

    pub fn rig_surface(self) -> &'static str {
        match self {
            Self::SerializableRunState => "rig::run::AgentRun / AgentRunStep / RUN_FORMAT",
            Self::DurableApprovalPause => "AgentRun serde + agent.resume(run)",
            Self::InlineApprovalHook => "AgentHook::on_dispatch → DispatchAction",
            Self::StreamingRunner => "AgentRunner::stream()",
            Self::TraceHooks => "rig telemetry / hooks (on_outcome, on_run_settled)",
            Self::UsageReporting => "PromptResponse usage + RunEntry host records",
            Self::Cancellation => "DispatchAction::stop / PromptError::Cancelled",
            Self::ToolExecutionLedger => "(missing) Forge ToolExecutionRecord status machine",
        }
    }

    pub fn forge_target(self) -> &'static str {
        match self {
            Self::SerializableRunState => "AgentRunState + CallModel|CallTools|AwaitApproval|Done",
            Self::DurableApprovalPause => "approval_state + pending_tool_calls resume",
            Self::InlineApprovalHook => "AwaitApproval / permission-gated tools",
            Self::StreamingRunner => "Agent streaming events to shells/OTLP",
            Self::TraceHooks => "TraceContext + redacted TraceSink / OTel export",
            Self::UsageReporting => "AgentRunState.usage",
            Self::Cancellation => "AgentRunStatus::Cancelled",
            Self::ToolExecutionLedger => "tool_execution_ledger (Forge-owned)",
        }
    }
}

/// Evaluate Rig against Forge Agent requirements and pick a path.
pub fn evaluate_rig_fit() -> RigFitReport {
    let mut blockers = Vec::new();
    for cap in RigCapability::ALL {
        if !cap.supported() {
            blockers.push(format!(
                "{}: Rig has no {} — Forge must own {}",
                format!("{:?}", cap),
                cap.rig_surface(),
                cap.forge_target()
            ));
        }
    }

    blockers.push(
        "crash_window: Rig CallTools answers once but does not mark InFlight → \
         Unknown after process death; Forge needs an external ledger"
            .into(),
    );
    blockers.push(
        "tool_identity: Rig resumes with host-rebuilt ToolSet; Forge must hash \
         tool schemas and fail closed on drift"
            .into(),
    );
    blockers.push(
        "msrv: rig-core requires Rust >= 1.97.1 while Forge workspace is 1.85; \
         keep the adapter feature-gated"
            .into(),
    );

    RigFitReport {
        run_state_mappable: RigCapability::SerializableRunState.supported(),
        approval_mappable: RigCapability::DurableApprovalPause.supported()
            && RigCapability::InlineApprovalHook.supported(),
        streaming_mappable: RigCapability::StreamingRunner.supported(),
        tracing_mappable: RigCapability::TraceHooks.supported(),
        blockers,
        decision: FitDecision::WrapRigWithLedger,
    }
}
