use std::sync::{Arc, Mutex};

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

pub trait TraceSink: Send + Sync {
    fn emit(&self, event: TraceEvent);
}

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

/// Bounded sink — drops when full (ADR-009 streaming backpressure stub).
pub struct BoundedTrace {
    inner: MemoryTrace,
    capacity: usize,
}

impl BoundedTrace {
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: MemoryTrace::new(),
            capacity,
        }
    }

    pub fn events(&self) -> Vec<TraceEvent> {
        self.inner.events()
    }
}

impl TraceSink for BoundedTrace {
    fn emit(&self, event: TraceEvent) {
        let mut ev = self.inner.events.lock().expect("poison");
        if ev.len() >= self.capacity {
            return;
        }
        ev.push(event);
    }
}
