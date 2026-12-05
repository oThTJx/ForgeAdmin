//! Usage accounting and run budgets (Plan 3A Task 5).

use std::sync::Mutex;
use std::time::Instant;

use crate::config::Purpose;
use crate::executor::FallbackReason;
use crate::provider::CompletionRequest;
use crate::registry::ModelDescriptor;

#[derive(Debug, Clone, PartialEq)]
pub struct UsageRecord {
    pub purpose: Purpose,
    pub provider: String,
    pub model: String,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cost_micros: u64,
    pub latency_ms: u64,
    pub fallback_reason: Option<FallbackReason>,
    pub run_id: Option<String>,
    pub estimated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetCheck {
    pub spent_micros: u64,
    pub reserved_micros: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostEstimate {
    pub prompt_tokens: u32,
    pub max_output_tokens: u32,
    pub reserved_micros: u64,
    pub estimated: bool,
}

/// Fallback tokenizer: `ceil(input_bytes / 4)`.
pub fn estimate_prompt_tokens(req: &CompletionRequest) -> u32 {
    let bytes: usize = req
        .messages
        .iter()
        .map(|m| m.content.len())
        .sum::<usize>()
        .saturating_add(
            req.tools
                .iter()
                .map(|t| t.name.len() + t.description.len() + t.parameters.to_string().len())
                .sum(),
        );
    let tokens = bytes.div_ceil(4);
    tokens.max(1) as u32
}

pub fn cost_micros(tokens: u32, cost_per_1k: f64) -> u64 {
    if tokens == 0 || cost_per_1k <= 0.0 {
        return 0;
    }
    let dollars = (tokens as f64 / 1000.0) * cost_per_1k;
    (dollars * 1_000_000.0).ceil() as u64
}

pub fn estimate_reservation(
    req: &CompletionRequest,
    desc: &ModelDescriptor,
    default_max_tokens: u32,
) -> CostEstimate {
    let prompt_tokens = estimate_prompt_tokens(req);
    let max_output_tokens = req.max_tokens.unwrap_or(default_max_tokens).max(1);
    let reserved_micros = cost_micros(prompt_tokens, desc.cost_per_1k_input)
        .saturating_add(cost_micros(max_output_tokens, desc.cost_per_1k_output));
    CostEstimate {
        prompt_tokens,
        max_output_tokens,
        reserved_micros,
        estimated: true,
    }
}

pub fn actual_cost(desc: &ModelDescriptor, input_tokens: u32, output_tokens: u32) -> u64 {
    cost_micros(input_tokens, desc.cost_per_1k_input)
        .saturating_add(cost_micros(output_tokens, desc.cost_per_1k_output))
}

/// In-memory budget + usage ledger for a single run (or process).
#[derive(Debug, Default)]
pub struct UsageLedger {
    spent_micros: Mutex<u64>,
    records: Mutex<Vec<UsageRecord>>,
}

impl UsageLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spent_micros(&self) -> u64 {
        *self.spent_micros.lock().expect("poison")
    }

    pub fn records(&self) -> Vec<UsageRecord> {
        self.records.lock().expect("poison").clone()
    }

    pub fn check(
        &self,
        budget_micros: u64,
        reserved_micros: u64,
    ) -> Result<BudgetCheck, BudgetExceeded> {
        let spent = self.spent_micros();
        if spent.saturating_add(reserved_micros) > budget_micros {
            return Err(BudgetExceeded {
                spent_micros: spent,
                reserved_micros,
                budget_micros,
            });
        }
        Ok(BudgetCheck {
            spent_micros: spent,
            reserved_micros,
        })
    }

    pub fn commit(&self, record: UsageRecord) {
        let mut spent = self.spent_micros.lock().expect("poison");
        *spent = spent.saturating_add(record.cost_micros);
        self.records.lock().expect("poison").push(record);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetExceeded {
    pub spent_micros: u64,
    pub reserved_micros: u64,
    pub budget_micros: u64,
}

/// Timing helper for latency_ms.
pub struct CallTimer {
    start: Instant,
}

impl CallTimer {
    pub fn start() -> Self {
        Self {
            start: Instant::now(),
        }
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}
