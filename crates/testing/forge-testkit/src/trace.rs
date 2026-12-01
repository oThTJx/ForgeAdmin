//! Lightweight in-process event log for assertions.

use crate::time::TestClock;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// One recorded test event.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceEvent {
    pub name: String,
    pub at: SystemTime,
    pub data: Option<Value>,
}

/// Shared append-only event log. Clone shares the same buffer.
#[derive(Debug, Clone, Default)]
pub struct TestTrace {
    events: Arc<Mutex<Vec<TraceEvent>>>,
}

impl TestTrace {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, name: impl Into<String>, at: SystemTime) {
        self.record_with(name, at, None);
    }

    pub fn record_with(&self, name: impl Into<String>, at: SystemTime, data: Option<Value>) {
        self.events.lock().expect("trace lock").push(TraceEvent {
            name: name.into(),
            at,
            data,
        });
    }

    pub fn record_now(&self, clock: &TestClock, name: impl Into<String>) {
        self.record(name, clock.now());
    }

    pub fn events(&self) -> Vec<TraceEvent> {
        self.events.lock().expect("trace lock").clone()
    }

    pub fn names(&self) -> Vec<String> {
        self.events()
            .into_iter()
            .map(|e| e.name)
            .collect()
    }

    pub fn clear(&self) {
        self.events.lock().expect("trace lock").clear();
    }

    pub fn contains(&self, name: &str) -> bool {
        self.events()
            .iter()
            .any(|e| e.name == name)
    }
}
