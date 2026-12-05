//! Run step contract and outputs.

use std::future::Future;
use std::pin::Pin;

use forge_kernel::core::ModuleContext;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct NewArtifact {
    pub name: String,
    pub bytes: Vec<u8>,
    pub content_type: String,
}

#[derive(Debug, Clone)]
pub struct StepOutput {
    pub output: Value,
    pub next: Option<String>,
    pub artifacts: Vec<NewArtifact>,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum StepError {
    #[error("transient: {0}")]
    Transient(String),
    #[error("fatal: {0}")]
    Fatal(String),
}

pub trait RunStep: Send + Sync {
    fn name(&self) -> &'static str;
    fn execute<'a>(
        &'a self,
        ctx: &'a ModuleContext,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<StepOutput, StepError>> + Send + 'a>>;
}

/// Idempotency key for a step attempt: `run:{id}:step:{name}:{attempt}`.
pub fn step_idempotency_key(run_id: &str, step: &str, attempt: u32) -> String {
    format!("run:{run_id}:step:{step}:{attempt}")
}
