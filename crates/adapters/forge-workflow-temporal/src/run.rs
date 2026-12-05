//! Temporal-shaped wiring for durable agent runs (Plan 5 Task 3).
//!
//! Hosts that enable `agent-run` + Temporal use [`TemporalWorkflowEngine`] as the
//! [`forge_contracts::workflow::WorkflowEngine`] behind `forge_run::RunWorkflow`.
//! This module only documents the mapping — no second workflow engine.

use crate::TemporalWorkflowEngine;
use forge_workflow::MemoryWorkflowEngine;
use std::sync::Arc;

/// Build a Temporal-backed engine for agent runs (fail-closed client by default).
pub fn agent_run_temporal_engine(namespace: impl Into<String>) -> Arc<TemporalWorkflowEngine> {
    Arc::new(TemporalWorkflowEngine::production(namespace))
}

/// In-process engine for CI / local evidence without Temporal.
pub fn agent_run_memory_engine() -> Arc<MemoryWorkflowEngine> {
    Arc::new(MemoryWorkflowEngine::new())
}
