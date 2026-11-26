use crate::tool::{ToolDefinition, ToolHandler, ToolRegistry};
use std::sync::Arc;

/// Module contribution — Capability-side only (ADR-004/009).
#[derive(Default)]
pub struct AgentContribution {
    pub tools: Vec<(ToolDefinition, Arc<dyn ToolHandler>)>,
}

impl AgentContribution {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tool(mut self, def: ToolDefinition, handler: Arc<dyn ToolHandler>) -> Self {
        self.tools.push((def, handler));
        self
    }

    pub fn merge(mut self, other: AgentContribution) -> Self {
        self.tools.extend(other.tools);
        self
    }

    pub fn into_registry(self) -> ToolRegistry {
        let mut reg = ToolRegistry::new();
        for (def, handler) in self.tools {
            reg.register(def, handler);
        }
        reg
    }
}
