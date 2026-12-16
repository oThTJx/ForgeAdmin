//! Invocation ledger → assistant cost telemetry adapter.

use std::sync::Arc;

use forge_assistant::CostLookup;
use forge_model::InvocationSink;

pub struct InvocationCostLookup {
    sink: Arc<dyn InvocationSink>,
}

impl InvocationCostLookup {
    pub fn new(sink: Arc<dyn InvocationSink>) -> Self {
        Self { sink }
    }
}

impl CostLookup for InvocationCostLookup {
    fn cost_micros_for_invocation(&self, invocation_id: &str) -> Option<u64> {
        self.sink
            .lookup(invocation_id)
            .map(|finish| finish.cost_micros)
            .filter(|micros| *micros > 0)
    }
}
