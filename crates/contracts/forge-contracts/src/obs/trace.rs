//! W3C Trace Context (traceparent) without inventing a Forge-only wire format.
//! Agent run trace events live here so adapters (e.g. `forge-obs`) do not depend
//! on the Agent runtime crate.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Structured agent-run events for sinks / exporters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceEvent {
    RunStarted {
        run_id: String,
    },
    StepStarted {
        run_id: String,
        seq: u64,
        tool: String,
    },
    StepFinished {
        run_id: String,
        seq: u64,
        tool: String,
    },
    ToolDenied {
        run_id: String,
        tool: String,
        reason: &'static str,
    },
    Cancelled {
        run_id: String,
    },
    RunFinished {
        run_id: String,
    },
}

/// Sink for [`TraceEvent`] (obs adapters implement this without depending on Agent).
pub trait TraceSink: Send + Sync {
    fn emit(&self, event: TraceEvent);
}

/// In-memory sink for tests and lightweight runners.
#[derive(Clone, Default)]
pub struct MemoryTrace {
    events: Arc<Mutex<Vec<TraceEvent>>>,
}

impl MemoryTrace {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn events(&self) -> Vec<TraceEvent> {
        self.events.lock().expect("poison").clone()
    }
}

impl TraceSink for MemoryTrace {
    fn emit(&self, event: TraceEvent) {
        self.events.lock().expect("poison").push(event);
    }
}

/// Propagated distributed-trace identity (W3C Trace Context).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceContext {
    pub trace_id: String,
    pub span_id: String,
    pub sampled: bool,
    /// Canonical `traceparent` header value.
    pub traceparent: String,
}

impl TraceContext {
    /// Create a new root context (random ids, sampled).
    pub fn new_root() -> Self {
        let trace_id = random_hex(16);
        let span_id = random_hex(8);
        Self::from_parts(trace_id, span_id, true)
    }

    pub fn from_parts(
        trace_id: impl Into<String>,
        span_id: impl Into<String>,
        sampled: bool,
    ) -> Self {
        let trace_id = trace_id.into();
        let span_id = span_id.into();
        let flags = if sampled { "01" } else { "00" };
        let traceparent = format!("00-{trace_id}-{span_id}-{flags}");
        Self {
            trace_id,
            span_id,
            sampled,
            traceparent,
        }
    }

    /// Parse from carrier headers. Invalid / missing `traceparent` → new root.
    pub fn from_headers<I, K, V>(headers: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        let mut traceparent = None;
        for (k, v) in headers {
            if k.as_ref().eq_ignore_ascii_case("traceparent") {
                traceparent = Some(v.as_ref().to_string());
                break;
            }
        }
        match traceparent.as_deref().and_then(parse_traceparent) {
            Some(ctx) => ctx,
            None => Self::new_root(),
        }
    }

    /// Inject W3C fields into a mutable string map carrier.
    pub fn inject_headers(&self, headers: &mut BTreeMap<String, String>) {
        headers.insert("traceparent".into(), self.traceparent.clone());
    }

    /// Child span sharing the same trace id.
    pub fn child_span(&self) -> Self {
        Self::from_parts(self.trace_id.clone(), random_hex(8), self.sampled)
    }

    pub fn to_map(&self) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        self.inject_headers(&mut m);
        m.insert("trace_id".into(), self.trace_id.clone());
        m.insert("span_id".into(), self.span_id.clone());
        m
    }
}

fn parse_traceparent(raw: &str) -> Option<TraceContext> {
    let parts: Vec<&str> = raw.trim().split('-').collect();
    if parts.len() != 4 || parts[0] != "00" {
        return None;
    }
    let trace_id = parts[1];
    let span_id = parts[2];
    let flags = parts[3];
    if trace_id.len() != 32 || span_id.len() != 16 || flags.len() != 2 {
        return None;
    }
    if !trace_id.chars().all(|c| c.is_ascii_hexdigit())
        || !span_id.chars().all(|c| c.is_ascii_hexdigit())
        || !flags.chars().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    // All-zero trace id is invalid per W3C.
    if trace_id.chars().all(|c| c == '0') || span_id.chars().all(|c| c == '0') {
        return None;
    }
    let sampled = flags == "01" || flags.ends_with('1');
    Some(TraceContext::from_parts(trace_id, span_id, sampled))
}

fn random_hex(bytes: usize) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut out = String::with_capacity(bytes * 2);
    while out.len() < bytes * 2 {
        let mut h = DefaultHasher::new();
        std::time::Instant::now().hash(&mut h);
        std::thread::current().id().hash(&mut h);
        out.len().hash(&mut h);
        let n = h.finish();
        out.push_str(&format!("{n:016x}"));
    }
    out.truncate(bytes * 2);
    // Avoid all-zero.
    if out.chars().all(|c| c == '0') {
        out.replace_range(0..1, "a");
    }
    out
}
