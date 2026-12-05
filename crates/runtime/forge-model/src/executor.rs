//! Retry / fallback / circuit breaker over providers (Plan 3A Task 4).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config::{AiConfig, ConfigError, Purpose};
use crate::provider::{Completion, CompletionRequest, Provider, ProviderError};
use crate::registry::ModelId;
use crate::router::{Requirements, RouteError};
use crate::usage::{
    actual_cost, estimate_reservation, CallTimer, UsageLedger, UsageRecord,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackReason {
    RateLimited,
    ServerError,
    Timeout,
}

impl FallbackReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RateLimited => "rate_limited",
            Self::ServerError => "server_error",
            Self::Timeout => "timeout",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayCompletion {
    pub completion: Completion,
    pub model: ModelId,
    pub attempted: Vec<String>,
    pub fallback_reason: Option<FallbackReason>,
    pub usage: Option<UsageRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GatewayError {
    #[error(transparent)]
    Route(#[from] RouteError),
    #[error("budget exceeded")]
    BudgetExceeded,
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error("circuit open for provider `{0}`")]
    CircuitOpen(String),
    #[error("no provider registered for `{0}`")]
    MissingProvider(String),
}

struct CircuitState {
    failures: u32,
    open_until: Option<Instant>,
}

impl Default for CircuitState {
    fn default() -> Self {
        Self {
            failures: 0,
            open_until: None,
        }
    }
}

/// Per-provider circuit: open after 3 consecutive failures for 30s; half-open probe.
pub struct CircuitBreaker {
    states: Mutex<HashMap<String, CircuitState>>,
    open_for: Duration,
    threshold: u32,
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self {
            states: Mutex::new(HashMap::new()),
            open_for: Duration::from_secs(30),
            threshold: 3,
        }
    }
}

impl CircuitBreaker {
    pub fn allow(&self, provider: &str) -> bool {
        let mut guard = self.states.lock().expect("poison");
        let state = guard.entry(provider.to_string()).or_default();
        if let Some(until) = state.open_until {
            if Instant::now() < until {
                return false;
            }
            state.open_until = None;
        }
        true
    }

    pub fn record_success(&self, provider: &str) {
        let mut guard = self.states.lock().expect("poison");
        let state = guard.entry(provider.to_string()).or_default();
        state.failures = 0;
        state.open_until = None;
    }

    pub fn record_failure(&self, provider: &str) {
        let mut guard = self.states.lock().expect("poison");
        let state = guard.entry(provider.to_string()).or_default();
        state.failures = state.failures.saturating_add(1);
        if state.failures >= self.threshold {
            state.open_until = Some(Instant::now() + self.open_for);
        }
    }
}

/// Purpose-routed completion facade used by assistant / runs.
pub struct ModelGateway {
    config: AiConfig,
    providers: HashMap<String, Arc<dyn Provider>>,
    circuits: CircuitBreaker,
    ledger: UsageLedger,
    force_primary_failures: AtomicU64,
    run_id: Option<String>,
}

impl ModelGateway {
    pub fn new(config: AiConfig) -> Result<Self, ConfigError> {
        Ok(Self {
            config,
            providers: HashMap::new(),
            circuits: CircuitBreaker::default(),
            ledger: UsageLedger::new(),
            force_primary_failures: AtomicU64::new(0),
            run_id: None,
        })
    }

    pub fn with_provider(mut self, name: impl Into<String>, provider: Arc<dyn Provider>) -> Self {
        self.providers.insert(name.into(), provider);
        self
    }

    pub fn with_run_id(mut self, run_id: impl Into<String>) -> Self {
        self.run_id = Some(run_id.into());
        self
    }

    pub fn config(&self) -> &AiConfig {
        &self.config
    }

    pub fn ledger(&self) -> &UsageLedger {
        &self.ledger
    }

    /// Test-only: next `n` attempts on the first candidate return RateLimited.
    pub fn force_rate_limits(&self, n: u64) {
        self.force_primary_failures.store(n, Ordering::SeqCst);
    }

    pub async fn complete(
        &self,
        purpose: Purpose,
        req: CompletionRequest,
    ) -> Result<GatewayCompletion, GatewayError> {
        let requirements = Requirements {
            tools: !req.tools.is_empty(),
            json_schema: req.json_schema.is_some(),
            vision: false,
            min_context: 0,
        };

        let candidates = eligible_candidates(&self.config, purpose, requirements)?;
        let mut attempted = Vec::new();
        let mut fallback_reason: Option<FallbackReason> = None;

        for (idx, model_id) in candidates.iter().enumerate() {
            attempted.push(model_id.0.clone());
            let desc = self
                .config
                .registry
                .get(&model_id.0)
                .ok_or_else(|| GatewayError::Route(RouteError::UnknownModel(model_id.0.clone())))?;

            // Budget gate before any provider I/O for this candidate.
            // External gateway_url: local budget is advisory only (owner is the gateway).
            let estimate = estimate_reservation(
                &req,
                desc,
                self.config.limits.max_tokens_per_call,
            );
            if let Err(exceeded) = self.ledger.check(
                self.config.limits.max_cost_per_run_micros,
                estimate.reserved_micros,
            ) {
                if self.config.uses_external_gateway() {
                    tracing::warn!(
                        target: "forge.model",
                        spent = exceeded.spent_micros,
                        reserved = exceeded.reserved_micros,
                        budget = exceeded.budget_micros,
                        "budget advisory exceeded under external gateway"
                    );
                } else {
                    return Err(GatewayError::BudgetExceeded);
                }
            }

            if !self.circuits.allow(&desc.provider) {
                fallback_reason = Some(FallbackReason::ServerError);
                continue;
            }

            let provider = self
                .providers
                .get(&desc.provider)
                .ok_or_else(|| GatewayError::MissingProvider(desc.provider.clone()))?;

            let mut call_req = req.clone();
            call_req.model = model_id.0.clone();

            let mut same_model_attempts = 0u8;
            loop {
                same_model_attempts += 1;
                let timer = CallTimer::start();
                let result = if idx == 0
                    && self.force_primary_failures.load(Ordering::SeqCst) > 0
                {
                    self.force_primary_failures.fetch_sub(1, Ordering::SeqCst);
                    Err(ProviderError::RateLimited)
                } else {
                    provider.complete(call_req.clone()).await
                };

                match result {
                    Ok(completion) => {
                        self.circuits.record_success(&desc.provider);
                        let reason = if idx > 0 { fallback_reason } else { None };
                        let cost = actual_cost(
                            desc,
                            completion.usage.input_tokens,
                            completion.usage.output_tokens,
                        );
                        let record = UsageRecord {
                            purpose,
                            provider: desc.provider.clone(),
                            model: model_id.0.clone(),
                            input_tokens: completion.usage.input_tokens,
                            output_tokens: completion.usage.output_tokens,
                            cost_micros: cost,
                            latency_ms: timer.elapsed_ms(),
                            fallback_reason: reason,
                            run_id: self.run_id.clone(),
                            estimated: false,
                        };
                        self.ledger.commit(record.clone());
                        tracing::info!(
                            target: "forge.model",
                            purpose = ?purpose,
                            model = %model_id.0,
                            provider = %desc.provider,
                            input_tokens = record.input_tokens,
                            output_tokens = record.output_tokens,
                            cost_micros = record.cost_micros,
                            latency_ms = record.latency_ms,
                            "model_completion"
                        );
                        return Ok(GatewayCompletion {
                            completion,
                            model: model_id.clone(),
                            attempted,
                            fallback_reason: reason,
                            usage: Some(record),
                        });
                    }
                    Err(err) => {
                        self.circuits.record_failure(&desc.provider);
                        let reason = match &err {
                            ProviderError::RateLimited => FallbackReason::RateLimited,
                            ProviderError::Timeout => FallbackReason::Timeout,
                            ProviderError::Server(_) => FallbackReason::ServerError,
                            ProviderError::Invalid(_) => return Err(GatewayError::Provider(err)),
                        };
                        fallback_reason = Some(reason);
                        let retryable = matches!(
                            reason,
                            FallbackReason::RateLimited
                                | FallbackReason::ServerError
                                | FallbackReason::Timeout
                        );
                        if retryable && same_model_attempts < 2 {
                            continue;
                        }
                        break;
                    }
                }
            }
        }

        Err(match fallback_reason {
            Some(FallbackReason::RateLimited) => GatewayError::Provider(ProviderError::RateLimited),
            Some(FallbackReason::Timeout) => GatewayError::Provider(ProviderError::Timeout),
            Some(FallbackReason::ServerError) => {
                GatewayError::Provider(ProviderError::Server("all candidates failed".into()))
            }
            None => GatewayError::Route(RouteError::NoEligibleModel {
                purpose,
                missing: vec!["provider"],
            }),
        })
    }
}

fn eligible_candidates(
    config: &AiConfig,
    purpose: Purpose,
    req: Requirements,
) -> Result<Vec<ModelId>, GatewayError> {
    let mut ordered = Vec::new();
    ordered.push(config.model_for(purpose).0.clone());
    if let Some(fb) = config.fallback.get(&purpose) {
        for id in fb {
            if !ordered.iter().any(|c| c == &id.0) {
                ordered.push(id.0.clone());
            }
        }
    }

    let mut filtered = Vec::new();
    for id in ordered {
        let Some(desc) = config.registry.get(&id) else {
            return Err(GatewayError::Route(RouteError::UnknownModel(id)));
        };
        if req.tools && !desc.capabilities.tools {
            continue;
        }
        if req.json_schema && !desc.capabilities.json_schema {
            continue;
        }
        if req.vision && !desc.capabilities.vision {
            continue;
        }
        if req.min_context > 0 && desc.context_window < req.min_context {
            continue;
        }
        filtered.push(ModelId(id));
    }

    if filtered.is_empty() {
        return Err(GatewayError::Route(RouteError::NoEligibleModel {
            purpose,
            missing: if req.tools {
                vec!["tools"]
            } else {
                vec!["eligible"]
            },
        }));
    }
    Ok(filtered)
}
