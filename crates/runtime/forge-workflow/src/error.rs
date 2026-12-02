pub use forge_contracts::workflow::WorkflowError as WorkflowRuntimeError;

pub type WorkflowResult<T> = Result<T, WorkflowRuntimeError>;
