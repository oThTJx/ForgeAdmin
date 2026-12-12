//! Best-effort assistant SLO telemetry (Plan D Task D1).
//!
//! Label values are fixed enums only — never user/tenant/run/prompt text.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// Optional lookup for known invocation cost (unknown stays excluded, never zero).
pub trait CostLookup: Send + Sync {
    fn cost_micros_for_invocation(&self, invocation_id: &str) -> Option<u64>;
}

/// Observation port for assistant turn SLO series.
pub trait AssistantTelemetry: Send + Sync {
    fn turn_started(&self, outcome: &'static str);
    fn ttft(&self, seconds: f64);
    fn event_appended(&self, kind: &'static str);
    fn approval_wait(&self, seconds: f64);
    fn recovery(&self, outcome: &'static str);
    fn terminal(&self, outcome: &'static str);
    fn duplicate_terminal(&self);
    fn cost(&self, micros: u64);
}

/// Default no-op sink used when the host does not install telemetry.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopTelemetry;

impl AssistantTelemetry for NoopTelemetry {
    fn turn_started(&self, _outcome: &'static str) {}
    fn ttft(&self, _seconds: f64) {}
    fn event_appended(&self, _kind: &'static str) {}
    fn approval_wait(&self, _seconds: f64) {}
    fn recovery(&self, _outcome: &'static str) {}
    fn terminal(&self, _outcome: &'static str) {}
    fn duplicate_terminal(&self) {}
    fn cost(&self, _micros: u64) {}
}

/// Catch panics so a broken metrics sink never fails a turn.
pub fn safe_telemetry(
    telemetry: &dyn AssistantTelemetry,
    op: impl FnOnce(&dyn AssistantTelemetry),
) {
    let _ = catch_unwind(AssertUnwindSafe(|| op(telemetry)));
}

pub fn safe_arc_telemetry(
    telemetry: &Option<Arc<dyn AssistantTelemetry>>,
    op: impl FnOnce(&dyn AssistantTelemetry),
) {
    if let Some(t) = telemetry {
        safe_telemetry(t.as_ref(), op);
    }
}

/// Map durable event kinds onto bounded metric labels.
pub fn event_kind_label(kind: &crate::agent_store::AssistantRunEventKind) -> &'static str {
    use crate::agent_store::AssistantRunEventKind::*;
    match kind {
        RunStarted => "run_started",
        MessageStarted { .. } => "message_started",
        TextDelta { .. } => "text_delta",
        MessageInterrupted { .. } => "message_interrupted",
        MessageRestarted { .. } => "message_restarted",
        MessageCompleted { .. } => "message_completed",
        ToolCallStarted { .. } => "tool_call_started",
        ToolResult { .. } => "tool_result",
        ApprovalRequired { .. } => "approval_required",
        ApprovalDecided { .. } => "approval_decided",
        RunFinished => "run_finished",
        RunCancelled => "run_cancelled",
        RunFailed { .. } => "run_failed",
    }
}

pub fn terminal_outcome_label(
    kind: &crate::agent_store::AssistantRunEventKind,
) -> Option<&'static str> {
    use crate::agent_store::AssistantRunEventKind::*;
    match kind {
        RunFinished => Some("done"),
        RunCancelled => Some("cancelled"),
        RunFailed { .. } => Some("failed"),
        _ => None,
    }
}
