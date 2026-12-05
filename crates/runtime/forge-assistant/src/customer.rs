//! Customer session bridge (Plan 3B Task 11).

use std::sync::Mutex;

use crate::profile::{AssistantProfile, Audience};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffRecord {
    pub session_id: String,
    pub principal_id: String,
    pub queue: String,
    pub note: String,
}

/// In-memory escalation sink for tests / single-process hosts.
#[derive(Debug, Default)]
pub struct HandoffLog {
    rows: Mutex<Vec<HandoffRecord>>,
}

impl HandoffLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn escalate(
        &self,
        session_id: impl Into<String>,
        principal_id: impl Into<String>,
        queue: impl Into<String>,
        note: impl Into<String>,
    ) -> HandoffRecord {
        let row = HandoffRecord {
            session_id: session_id.into(),
            principal_id: principal_id.into(),
            queue: queue.into(),
            note: note.into(),
        };
        self.rows.lock().expect("poison").push(row.clone());
        row
    }

    pub fn rows(&self) -> Vec<HandoffRecord> {
        self.rows.lock().expect("poison").clone()
    }
}

/// Fail closed if a profile is not customer-facing.
pub fn require_customer(profile: &AssistantProfile) -> Result<(), String> {
    if profile.audience != Audience::Customer {
        return Err("customer route requires Audience::Customer".into());
    }
    Ok(())
}

/// Customer catalog: only tools listed on the customer profile (absent = empty).
pub fn customer_tool_allowlist(profile: &AssistantProfile) -> &[String] {
    &profile.tools
}
