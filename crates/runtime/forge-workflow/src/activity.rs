//! Activity helpers shared by in-process engines.

use forge_contracts::workflow::{ActivityInvocation, WorkflowError};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityOutcome {
    pub invocation: ActivityInvocation,
    pub output: Value,
}

/// Optional host-side activity executor used by tests / workers.
pub trait ActivityRunner: Send + Sync {
    fn run(&self, invocation: &ActivityInvocation) -> Result<Value, WorkflowError>;
}
