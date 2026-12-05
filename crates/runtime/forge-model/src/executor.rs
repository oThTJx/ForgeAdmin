//! Completion executor: retry, fallback, circuit breaker (Plan 3A Task 4).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::{AiConfig, ConfigError, Purpose};
use crate::provider::{Completion, CompletionRequest, Provider, ProviderError};
use crate::registry::ModelId;
use crate::router::{resolve, Requirements, RouteError};
use crate::usage::{actual_cost_micros, BudgetExceeded, BudgetLedger};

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

    fn from_error(err: &ProviderError) -> Option<Self> {
        match err {
            ProviderError::RateLimited => Some(Self::RateLimited),
            ProviderError::Timeout => Some(Self::Timeout),
            ProviderError::Server(_) => Some(Self::ServerError),
            ProviderError::Invalid(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionReport {
    pub completion: Completion,
    pub model: ModelId,
    pub fallback_reason: Option<FallbackReason>,
    pub attempts: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum ExecuteError {
    #[error(transparent)]
    Route(#[from] RouteError),
    #[error("provider failed after retries: {0}")]
    Provider(ProviderError),
    #[error("circuit open for model `{model}`")]
    CircuitOpen { model: String },
}

#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    #[error(transparent)]
    Route(#[from] RouteError),
    #[error(transparent)]
    BudgetExceeded(#[from] BudgetExceeded),
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error(transparent)]
    Execute(#[from] ExecuteError),
    #[error(transparent)]
    Config(#[from] ConfigError),
}

#[derive(Debug, Default)]
struct Circuit {
    failures: u32,
    open_until: Option<Instant>,
}

/// Process-local circuit state (3 consecutive failures → 30s open).
#[derive(Debug, Default)]
pub struct CircuitBreaker {
    inner: Mutex<HashMap<String, Circuit>>,
}

impl CircuitBreaker {
    pub fn new() -> Self {
        Self::default()
    }

    fn allow(&self, model: &str) -> bool {
        let mut guard = self.inner.lock().expect("poison");
        let c = guard.entry(model.to_string()).or_default();
        if let Some(until) = c.open_until {
            if Instant::now() < until {
                return false;
            }
            // half-open: allow one probe
            c.open_until = None;
            c.failures = 0;
        }
        true
    }

    fn record_success(&self, model: &str) {
        let mut guard = self.inner.lock().expect("poison");
        guard.insert(model.to_string(), Circuit::default());
    }

    fn record_failure(&self, model: &str) {
        let mut guard = self.inner.lock().expect("poison");
        let c = guard.entry(model.to_string()).or_default();
        c.failures = c.failures.saturating_add(1);
        if c.failures >= 3 {
            c.open_until = Some(Instant::now() + Duration::from_secs(30));
        }
    }
}

fn eligible(config: &AiConfig, id: &ModelId, req: Requirements) -> bool {
    let Some(desc) = config.registry.get(id.as_str()) else {
        return false;
    };
    if req.tools && !desc.capabilities.tools {
        return false;
    }
    if req.json_schema && !desc.capabilities.json_schema {
        return false;
    }
    if req.vision && !desc.capabilities.vision {
        return false;
    }
    if req.min_context > 0 && desc.context_window < req.min_context {
        return false;
    }
    true
}

/// One same-model retry for 429/5xx/timeout, then one fallback attempt.
/// Non-eligible fallbacks (e.g. non-tool for tool-use) are skipped.
pub async fn execute(
    config: &AiConfig,
    purpose: Purpose,
    req: Requirements,
    mut completion: CompletionRequest,
    provider: &dyn Provider,
    circuits: &CircuitBreaker,
) -> Result<ExecutionReport, ExecuteError> {
    let primary = resolve(config, purpose, req)?;
    let mut chain = vec![primary.clone()];
    if let Some(fb) = config.fallback.get(&purpose) {
        for id in fb {
            if id != &primary && eligible(config, id, req) {
                chain.push(id.clone());
            }
        }
    }

    let mut last_err: Option<ProviderError> = None;
    let mut fallback_reason = None;
    let mut attempts = 0u32;

    for (i, model) in chain.into_iter().enumerate() {
        if !circuits.allow(model.as_str()) {
            if i == 0 {
                return Err(ExecuteError::CircuitOpen {
                    model: model.0.clone(),
                });
            }
            continue;
        }
        completion.model = model.0.clone();
        // Same-model: initial + one retry.
        for try_n in 0..2 {
            attempts += 1;
            match provider.complete(completion.clone()).await {
                Ok(out) => {
                    circuits.record_success(model.as_str());
                    return Ok(ExecutionReport {
                        completion: out,
                        model,
                        fallback_reason: if i > 0 { fallback_reason } else { None },
                        attempts,
                    });
                }
                Err(err) => {
                    circuits.record_failure(model.as_str());
                    let reason = FallbackReason::from_error(&err);
                    last_err = Some(err);
                    if reason.is_none() {
                        break;
                    }
                    fallback_reason = reason;
                    if try_n == 0 {
                        continue; // same-model retry
                    }
                }
            }
            break; // move to fallback
        }
    }

    Err(ExecuteError::Provider(
        last_err.unwrap_or_else(|| ProviderError::Server("exhausted".into())),
    ))
}

/// Facade used by assistant / durable runs (purpose only — no hard-coded model names).
pub struct ModelGateway {
    pub config: AiConfig,
    circuits: CircuitBreaker,
    pub budget: BudgetLedger,
}

impl ModelGateway {
    pub fn new(config: AiConfig) -> Result<Self, ConfigError> {
        if !config.enabled() {
            return Err(ConfigError::Invalid(
                "[ai] is disabled; enable the profile section to use ModelGateway".into(),
            ));
        }
        Ok(Self {
            config,
            circuits: CircuitBreaker::new(),
            budget: BudgetLedger::new(),
        })
    }

    pub async fn complete(
        &self,
        purpose: Purpose,
        req: CompletionRequest,
        requirements: Requirements,
        provider: &dyn Provider,
    ) -> Result<ExecutionReport, GatewayError> {
        let model = resolve(&self.config, purpose, requirements)?;
        let reserved = self.budget.reserve(&self.config, &model, &req)?;
        let started = Instant::now();
        let report = match execute(
            &self.config,
            purpose,
            requirements,
            req,
            provider,
            &self.circuits,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                self.budget.release_reservation(reserved);
                return Err(GatewayError::Execute(e));
            }
        };
        let cost = actual_cost_micros(&self.config, &report.model, &report.completion.usage);
        let provider_name = self
            .config
            .registry
            .get(report.model.as_str())
            .map(|d| d.provider.clone())
            .unwrap_or_default();
        self.budget.settle(
            reserved,
            purpose,
            provider_name,
            report.model.0.clone(),
            report.completion.usage,
            cost,
            started,
            report.fallback_reason,
            None,
        );
        Ok(report)
    }
}
