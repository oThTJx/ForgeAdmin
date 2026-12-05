//! Usage accounting and budgets (Plan 3A Task 5).

use std::sync::Mutex;
use std::time::Instant;

use crate::config::{AiConfig, Purpose};
use crate::provider::{CompletionRequest, Usage};
use crate::registry::ModelId;
use crate::executor::FallbackReason;

#[derive(Debug, Clone, PartialEq)]
pub struct UsageRecord {
    pub purpose: Purpose,
    pub provider: String,
    pub model: String,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cost_micros: u64,
    pub latency_ms: u64,
    pub fallback_reason: Option<&'static str>,
    pub run_id: Option<String>,
    pub estimated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetCheck {
    pub spent_micros: u64,
    pub reserved_micros: u64,
}

/// Estimate prompt tokens: `ceil(input_bytes / 4)` (no tokenizer in 0.3).
pub fn estimate_prompt_tokens(req: &CompletionRequest) -> u32 {
    let bytes: usize = req.messages.iter().map(|m| m.content.len()).sum();
    let tools: usize = req
        .tools
        .iter()
        .map(|t| t.name.len() + t.description.len() + t.parameters.to_string().len())
        .sum();
    let total = bytes.saturating_add(tools);
    ((total + 3) / 4) as u32
}

pub fn estimate_cost_micros(
    config: &AiConfig,
    model: &ModelId,
    prompt_tokens: u32,
    max_out: u32,
) -> Option<u64> {
    let desc = config.registry.get(model.as_str())?;
    let in_cost = (prompt_tokens as f64 / 1000.0) * desc.cost_per_1k_input;
    let out_cost = (max_out as f64 / 1000.0) * desc.cost_per_1k_output;
    Some(((in_cost + out_cost) * 1_000_000.0).ceil() as u64)
}

pub fn actual_cost_micros(config: &AiConfig, model: &ModelId, usage: &Usage) -> u64 {
    let Some(desc) = config.registry.get(model.as_str()) else {
        return 0;
    };
    let in_cost = (usage.input_tokens as f64 / 1000.0) * desc.cost_per_1k_input;
    let out_cost = (usage.output_tokens as f64 / 1000.0) * desc.cost_per_1k_output;
    ((in_cost + out_cost) * 1_000_000.0).ceil() as u64
}

/// Per-run budget ledger (fail closed when reserved estimate exceeds limit).
#[derive(Debug, Default)]
pub struct BudgetLedger {
    spent_micros: Mutex<u64>,
    records: Mutex<Vec<UsageRecord>>,
}

impl BudgetLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check(&self) -> BudgetCheck {
        let spent = *self.spent_micros.lock().expect("poison");
        BudgetCheck {
            spent_micros: spent,
            reserved_micros: 0,
        }
    }

    /// Reserve estimated cost; returns Err if over budget.
    pub fn reserve(
        &self,
        config: &AiConfig,
        model: &ModelId,
        req: &CompletionRequest,
    ) -> Result<u64, BudgetExceeded> {
        let prompt = estimate_prompt_tokens(req);
        let max_out = req
            .max_tokens
            .unwrap_or(config.limits.max_tokens_per_call)
            .min(config.limits.max_tokens_per_call);
        let estimate = estimate_cost_micros(config, model, prompt, max_out).unwrap_or(0);
        let mut spent = self.spent_micros.lock().expect("poison");
        if spent.saturating_add(estimate) > config.limits.max_cost_per_run_micros {
            return Err(BudgetExceeded {
                spent_micros: *spent,
                estimate_micros: estimate,
                limit_micros: config.limits.max_cost_per_run_micros,
            });
        }
        *spent = spent.saturating_add(estimate);
        Ok(estimate)
    }

    /// Settle after a call: replace reservation with actual cost and append a row.
    pub fn settle(
        &self,
        reserved: u64,
        purpose: Purpose,
        provider: String,
        model: String,
        usage: Usage,
        cost_micros: u64,
        started: Instant,
        fallback_reason: Option<FallbackReason>,
        run_id: Option<String>,
    ) {
        let mut spent = self.spent_micros.lock().expect("poison");
        *spent = spent.saturating_sub(reserved).saturating_add(cost_micros);
        self.records.lock().expect("poison").push(UsageRecord {
            purpose,
            provider,
            model,
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cost_micros,
            latency_ms: started.elapsed().as_millis() as u64,
            fallback_reason: fallback_reason.map(|r| r.as_str()),
            run_id,
            estimated: false,
        });
    }

    pub fn records(&self) -> Vec<UsageRecord> {
        self.records.lock().expect("poison").clone()
    }

    /// Undo a reservation when the provider call fails before settle.
    pub fn release_reservation(&self, reserved: u64) {
        let mut spent = self.spent_micros.lock().expect("poison");
        *spent = spent.saturating_sub(reserved);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "budget exceeded: spent={spent_micros} estimate={estimate_micros} limit={limit_micros}"
)]
pub struct BudgetExceeded {
    pub spent_micros: u64,
    pub estimate_micros: u64,
    pub limit_micros: u64,
}
