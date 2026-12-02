//! Bridge Agent [`TraceSink`] events into `tracing` with redaction.

use crate::redaction::Redactor;
use forge_contracts::obs::{TraceEvent, TraceSink};
use serde_json::json;
use std::sync::Mutex;

/// [`TraceSink`] that emits structured `tracing` events after redaction.
pub struct TracingTraceSink {
    redactor: Redactor,
    last: Mutex<Vec<TraceEvent>>,
}

impl TracingTraceSink {
    pub fn new(redactor: Redactor) -> Self {
        Self {
            redactor,
            last: Mutex::new(Vec::new()),
        }
    }

    pub fn events(&self) -> Vec<TraceEvent> {
        self.last.lock().expect("poison").clone()
    }

    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }
}

impl TraceSink for TracingTraceSink {
    fn emit(&self, event: TraceEvent) {
        let attrs = match &event {
            TraceEvent::RunStarted { run_id } => json!({ "run_id": run_id }),
            TraceEvent::StepStarted { run_id, seq, tool } => {
                json!({ "run_id": run_id, "seq": seq, "tool": tool })
            }
            TraceEvent::StepFinished { run_id, seq, tool } => {
                json!({ "run_id": run_id, "seq": seq, "tool": tool })
            }
            TraceEvent::ToolDenied {
                run_id,
                tool,
                reason,
            } => json!({ "run_id": run_id, "tool": tool, "reason": reason }),
            TraceEvent::Cancelled { run_id } => json!({ "run_id": run_id }),
            TraceEvent::RunFinished { run_id } => json!({ "run_id": run_id }),
        };
        let safe = self.redactor.redact_value(&attrs);
        tracing::info!(target: "forge.agent.trace", event = ?event, attrs = %safe, "agent_trace");
        self.last.lock().expect("poison").push(event);
    }
}
