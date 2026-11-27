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
