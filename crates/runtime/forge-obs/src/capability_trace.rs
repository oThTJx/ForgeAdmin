//! Capability invocation tracing (Plan 4C).
//!
//! Spans carry W3C `traceparent` and `capability.id`. A deny before execute
//! emits a diagnostic event and never opens a handler span.

use forge_contracts::obs::TraceContext;
use serde_json::{json, Value};

/// Decision recorded on a capability call span / metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityDecision {
    Allow,
    Deny,
}

impl CapabilityDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }
}

/// Attributes attached to a capability span (HTTP or Agent projection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitySpanAttrs {
    pub traceparent: String,
    pub capability_id: String,
    pub decision: CapabilityDecision,
}

/// In-memory recorder for contract tests (no OTel backend required).
#[derive(Debug, Default)]
pub struct CapabilityTraceRecorder {
    spans: std::sync::Mutex<Vec<CapabilitySpanRecord>>,
    events: std::sync::Mutex<Vec<CapabilityTraceEvent>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitySpanRecord {
    pub kind: CapabilitySpanKind,
    pub attrs: CapabilitySpanAttrs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilitySpanKind {
    /// Outer capability attempt (always present).
    Attempt,
    /// Inner handler span (only when allowed).
    Handler,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapabilityTraceEvent {
    /// Emitted when policy denies before the handler runs.
    DeniedBeforeExecute {
        capability_id: String,
        traceparent: String,
        reason: String,
    },
}

impl CapabilityTraceRecorder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spans(&self) -> Vec<CapabilitySpanRecord> {
        self.spans.lock().expect("poison").clone()
    }

    pub fn events(&self) -> Vec<CapabilityTraceEvent> {
        self.events.lock().expect("poison").clone()
    }

    /// Start a capability attempt under `parent` (or a new root).
    pub fn begin_attempt(
        &self,
        parent: Option<&TraceContext>,
        capability_id: impl Into<String>,
    ) -> CapabilityAttempt<'_> {
        let ctx = parent.cloned().unwrap_or_else(TraceContext::new_root);
        let child = ctx.child_span();
        CapabilityAttempt {
            recorder: self,
            capability_id: capability_id.into(),
            ctx: child,
            finished: false,
        }
    }
}

/// Active capability attempt; must call [`deny`](Self::deny) or [`allow`](Self::allow).
pub struct CapabilityAttempt<'a> {
    recorder: &'a CapabilityTraceRecorder,
    capability_id: String,
    ctx: TraceContext,
    finished: bool,
}

impl CapabilityAttempt<'_> {
    pub fn traceparent(&self) -> &str {
        &self.ctx.traceparent
    }

    pub fn context(&self) -> &TraceContext {
        &self.ctx
    }

    pub fn capability_id(&self) -> &str {
        &self.capability_id
    }

    /// Record deny-before-execute: attempt span + event, **no** handler span.
    pub fn deny(mut self, reason: impl Into<String>) {
        let reason = reason.into();
        let attrs = CapabilitySpanAttrs {
            traceparent: self.ctx.traceparent.clone(),
            capability_id: self.capability_id.clone(),
            decision: CapabilityDecision::Deny,
        };
        self.recorder
            .spans
            .lock()
            .expect("poison")
            .push(CapabilitySpanRecord {
                kind: CapabilitySpanKind::Attempt,
                attrs: attrs.clone(),
            });
        self.recorder
            .events
            .lock()
            .expect("poison")
            .push(CapabilityTraceEvent::DeniedBeforeExecute {
                capability_id: self.capability_id.clone(),
                traceparent: self.ctx.traceparent.clone(),
                reason,
            });
        tracing::info!(
            target: "forge.capability",
            traceparent = %attrs.traceparent,
            capability.id = %attrs.capability_id,
            decision = "deny",
            "capability_denied_before_execute"
        );
        self.finished = true;
    }

    /// Allow and open a handler span; returns attrs for metrics.
    pub fn allow(mut self) -> CapabilitySpanAttrs {
        let attrs = CapabilitySpanAttrs {
            traceparent: self.ctx.traceparent.clone(),
            capability_id: self.capability_id.clone(),
            decision: CapabilityDecision::Allow,
        };
        {
            let mut spans = self.recorder.spans.lock().expect("poison");
            spans.push(CapabilitySpanRecord {
                kind: CapabilitySpanKind::Attempt,
                attrs: attrs.clone(),
            });
            spans.push(CapabilitySpanRecord {
                kind: CapabilitySpanKind::Handler,
                attrs: attrs.clone(),
            });
        }
        tracing::info!(
            target: "forge.capability",
            traceparent = %attrs.traceparent,
            capability.id = %attrs.capability_id,
            decision = "allow",
            "capability_handler"
        );
        self.finished = true;
        attrs
    }

    pub fn to_json(&self) -> Value {
        json!({
            "traceparent": self.ctx.traceparent,
            "capability.id": self.capability_id,
        })
    }
}

impl Drop for CapabilityAttempt<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let attrs = CapabilitySpanAttrs {
                traceparent: self.ctx.traceparent.clone(),
                capability_id: self.capability_id.clone(),
                decision: CapabilityDecision::Deny,
            };
            self.recorder
                .spans
                .lock()
                .expect("poison")
                .push(CapabilitySpanRecord {
                    kind: CapabilitySpanKind::Attempt,
                    attrs,
                });
        }
    }
}
