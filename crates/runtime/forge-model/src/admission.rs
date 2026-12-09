//! Local RPM/TPM/concurrency admission plus shared budget checks.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use forge_module_ai_api::{error_codes, ProviderFeedback};
use serde::{Deserialize, Serialize};

use crate::budget::{BudgetLease, BudgetLedger, BudgetRequest};
use crate::preset::RateLimitPolicy;
use crate::snapshot::SharedControlPlane;

const WINDOW_MS: u64 = 60_000;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateLimitScope {
    Connection(String),
    Credential(String),
    Deployment(String),
}

#[derive(Debug, Clone)]
pub struct AdmissionContext {
    pub scope: RateLimitScope,
    pub now_unix_ms: u64,
    pub estimated_tokens: u64,
    pub tenant_id: Option<String>,
    pub budget_micros: Option<u64>,
    pub reserve_micros: Option<u64>,
    /// Route-bound admission policy id from the live control plane (optional).
    pub policy_id: Option<String>,
}

pub struct AdmissionLease {
    pub scope: RateLimitScope,
    pub tokens: u64,
    inner: Option<LeaseInner>,
}

impl std::fmt::Debug for AdmissionLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdmissionLease")
            .field("scope", &self.scope)
            .field("tokens", &self.tokens)
            .finish()
    }
}

struct LeaseInner {
    shared: Arc<SharedAdmissionState>,
    scope: RateLimitScope,
    budget: Option<BudgetLease>,
    children: Vec<AdmissionLease>,
}

impl AdmissionLease {
    pub fn release(mut self) {
        self.release_inner();
    }

    /// Settle a successful call against the reserved budget (if any).
    pub fn commit_budget(&mut self, actual_micros: u64) {
        if let Some(inner) = self.inner.as_mut() {
            if let Some(budget) = inner.budget.take() {
                if let Some(ledger) = &inner.shared.budget {
                    ledger.commit(budget, actual_micros);
                }
            }
        }
    }

    fn release_inner(&mut self) {
        if let Some(inner) = self.inner.take() {
            for mut child in inner.children {
                child.release_inner();
            }
            inner.shared.release_slot(&inner.scope);
            if let Some(budget) = inner.budget {
                if let Some(ledger) = &inner.shared.budget {
                    ledger.release(budget);
                }
            }
        }
    }
}

impl Drop for AdmissionLease {
    fn drop(&mut self) {
        self.release_inner();
    }
}

#[derive(Debug)]
pub enum AdmissionDecision {
    Allowed {
        lease: Box<AdmissionLease>,
        rate_delayed_ms: u64,
    },
    Denied {
        code: &'static str,
        message: String,
        retry_after_ms: Option<u64>,
    },
}

pub trait AdmissionController: Send + Sync {
    fn acquire(&self, ctx: &AdmissionContext) -> AdmissionDecision;
    fn apply_provider_feedback(&self, scope: &RateLimitScope, feedback: &ProviderFeedback);
}

#[derive(Default)]
struct WindowCounters {
    request_times: VecDeque<u64>,
    token_events: VecDeque<(u64, u64)>,
    in_flight: u32,
    cooldown_until_unix_ms: Option<u64>,
    remaining_requests: Option<u64>,
    remaining_tokens: Option<u64>,
}

struct SharedAdmissionState {
    policy: RateLimitPolicy,
    state: Mutex<BTreeMap<RateLimitScope, WindowCounters>>,
    budget: Option<Arc<dyn BudgetLedger>>,
}

impl SharedAdmissionState {
    fn prune(window: &mut WindowCounters, now: u64) {
        let cutoff = now.saturating_sub(WINDOW_MS);
        while window.request_times.front().is_some_and(|t| *t < cutoff) {
            window.request_times.pop_front();
        }
        while window
            .token_events
            .front()
            .is_some_and(|(t, _)| *t < cutoff)
        {
            window.token_events.pop_front();
        }
        if window
            .cooldown_until_unix_ms
            .is_some_and(|until| until <= now)
        {
            window.cooldown_until_unix_ms = None;
        }
    }

    fn tokens_in_window(window: &WindowCounters) -> u64 {
        window.token_events.iter().map(|(_, n)| *n).sum()
    }

    fn release_slot(&self, scope: &RateLimitScope) {
        let mut state = self.state.lock().expect("admission lock");
        if let Some(window) = state.get_mut(scope) {
            window.in_flight = window.in_flight.saturating_sub(1);
        }
    }
}

pub struct InMemoryAdmissionController {
    shared: Arc<SharedAdmissionState>,
    control_plane: Option<SharedControlPlane>,
}

impl InMemoryAdmissionController {
    pub fn new(policy: RateLimitPolicy) -> Self {
        Self {
            shared: Arc::new(SharedAdmissionState {
                policy,
                state: Mutex::new(BTreeMap::new()),
                budget: None,
            }),
            control_plane: None,
        }
    }

    pub fn with_budget(policy: RateLimitPolicy, budget: Arc<dyn BudgetLedger>) -> Self {
        Self {
            shared: Arc::new(SharedAdmissionState {
                policy,
                state: Mutex::new(BTreeMap::new()),
                budget: Some(budget),
            }),
            control_plane: None,
        }
    }

    /// Resolve rate limits from the live control-plane catalog when `policy_id` is set.
    pub fn with_control_plane(mut self, control_plane: SharedControlPlane) -> Self {
        self.control_plane = Some(control_plane);
        self
    }

    /// Unbound routes use the process default. A bound `policy_id` that is missing
    /// from the live catalog (or an unbound control plane) fails closed.
    fn resolve_policy(&self, ctx: &AdmissionContext) -> Result<RateLimitPolicy, AdmissionDecision> {
        match ctx.policy_id.as_deref() {
            None => Ok(self.shared.policy.clone()),
            Some(id) => {
                let Some(cp) = &self.control_plane else {
                    return Err(AdmissionDecision::Denied {
                        code: error_codes::AI_INVALID_REQUEST,
                        message: format!(
                            "admission policy `{id}` required but control plane is unbound"
                        ),
                        retry_after_ms: None,
                    });
                };
                match cp.get().admission_policies.by_id.get(id) {
                    Some(record) => Ok(record.policy.clone()),
                    None => Err(AdmissionDecision::Denied {
                        code: error_codes::AI_INVALID_REQUEST,
                        message: format!("unknown admission policy `{id}`"),
                        retry_after_ms: None,
                    }),
                }
            }
        }
    }

    fn deny(
        shared: &SharedAdmissionState,
        budget_lease: Option<BudgetLease>,
        code: &'static str,
        message: String,
        retry_after_ms: Option<u64>,
    ) -> AdmissionDecision {
        if let Some(lease) = budget_lease {
            if let Some(ledger) = &shared.budget {
                ledger.release(lease);
            }
        }
        AdmissionDecision::Denied {
            code,
            message,
            retry_after_ms,
        }
    }
}

impl AdmissionController for InMemoryAdmissionController {
    fn acquire(&self, ctx: &AdmissionContext) -> AdmissionDecision {
        let shared = &self.shared;
        let policy = match self.resolve_policy(ctx) {
            Ok(policy) => policy,
            Err(denied) => return denied,
        };
        let budget_lease = if let (Some(ledger), Some(tenant), Some(budget), Some(reserve)) = (
            shared.budget.as_ref(),
            ctx.tenant_id.as_ref(),
            ctx.budget_micros,
            ctx.reserve_micros,
        ) {
            match ledger.reserve(&BudgetRequest {
                tenant_id: tenant.clone(),
                budget_micros: budget,
                reserve_micros: reserve,
            }) {
                Ok(lease) => Some(lease),
                Err(err) => {
                    return AdmissionDecision::Denied {
                        code: err.code(),
                        message: err.message().to_string(),
                        retry_after_ms: None,
                    };
                }
            }
        } else {
            None
        };

        let mut state = shared.state.lock().expect("admission lock");
        let window = state.entry(ctx.scope.clone()).or_default();
        SharedAdmissionState::prune(window, ctx.now_unix_ms);

        if let Some(until) = window.cooldown_until_unix_ms {
            if until > ctx.now_unix_ms {
                let retry = until.saturating_sub(ctx.now_unix_ms);
                drop(state);
                return Self::deny(
                    shared,
                    budget_lease,
                    error_codes::AI_RATE_LIMITED,
                    format!("scope {:?} is cooling down", ctx.scope),
                    Some(retry),
                );
            }
        }

        if let Some(max) = policy.max_concurrency {
            if window.in_flight >= max {
                drop(state);
                return Self::deny(
                    shared,
                    budget_lease,
                    error_codes::AI_RATE_LIMITED,
                    format!("concurrency limit `{max}` reached for {:?}", ctx.scope),
                    None,
                );
            }
        }

        if let Some(rpm) = policy.requests_per_minute {
            if window.request_times.len() as u32 >= rpm {
                let retry = window
                    .request_times
                    .front()
                    .map(|t| t.saturating_add(WINDOW_MS).saturating_sub(ctx.now_unix_ms))
                    .unwrap_or(1_000)
                    .max(1);
                drop(state);
                return Self::deny(
                    shared,
                    budget_lease,
                    error_codes::AI_RATE_LIMITED,
                    format!("requests_per_minute `{rpm}` exceeded for {:?}", ctx.scope),
                    Some(retry),
                );
            }
        }

        if let Some(tpm) = policy.tokens_per_minute {
            let used = SharedAdmissionState::tokens_in_window(window);
            if used.saturating_add(ctx.estimated_tokens) > tpm as u64 {
                drop(state);
                return Self::deny(
                    shared,
                    budget_lease,
                    error_codes::AI_RATE_LIMITED,
                    format!("tokens_per_minute `{tpm}` exceeded for {:?}", ctx.scope),
                    Some(1_000),
                );
            }
        }

        if let Some(0) = window.remaining_requests {
            let retry = window
                .cooldown_until_unix_ms
                .map(|u| u.saturating_sub(ctx.now_unix_ms));
            drop(state);
            return Self::deny(
                shared,
                budget_lease,
                error_codes::AI_RATE_LIMITED,
                "provider remaining requests exhausted".into(),
                retry,
            );
        }
        if let Some(remaining) = window.remaining_tokens {
            if remaining < ctx.estimated_tokens {
                drop(state);
                return Self::deny(
                    shared,
                    budget_lease,
                    error_codes::AI_RATE_LIMITED,
                    "provider remaining tokens insufficient".into(),
                    None,
                );
            }
        }

        window.request_times.push_back(ctx.now_unix_ms);
        if ctx.estimated_tokens > 0 {
            window
                .token_events
                .push_back((ctx.now_unix_ms, ctx.estimated_tokens));
        }
        window.in_flight = window.in_flight.saturating_add(1);
        if let Some(remaining) = window.remaining_requests.as_mut() {
            *remaining = remaining.saturating_sub(1);
        }
        if let Some(remaining) = window.remaining_tokens.as_mut() {
            *remaining = remaining.saturating_sub(ctx.estimated_tokens);
        }
        drop(state);

        AdmissionDecision::Allowed {
            lease: Box::new(AdmissionLease {
                scope: ctx.scope.clone(),
                tokens: ctx.estimated_tokens,
                inner: Some(LeaseInner {
                    shared: Arc::clone(&self.shared),
                    scope: ctx.scope.clone(),
                    budget: budget_lease,
                    children: Vec::new(),
                }),
            }),
            rate_delayed_ms: 0,
        }
    }

    fn apply_provider_feedback(&self, scope: &RateLimitScope, feedback: &ProviderFeedback) {
        let mut state = self.shared.state.lock().expect("admission lock");
        let window = state.entry(scope.clone()).or_default();
        if let Some(retry) = feedback.retry_after_ms {
            let now = now_unix_ms();
            window.cooldown_until_unix_ms = Some(now.saturating_add(retry));
        }
        if feedback.remaining_requests.is_some() {
            window.remaining_requests = feedback.remaining_requests;
        }
        if feedback.remaining_tokens.is_some() {
            window.remaining_tokens = feedback.remaining_tokens;
        }
        if let Some(reset) = feedback.request_reset_at_unix_ms {
            window.cooldown_until_unix_ms = Some(
                window
                    .cooldown_until_unix_ms
                    .map(|c| c.max(reset))
                    .unwrap_or(reset),
            );
        }
    }
}

/// Ordered composition of admission controllers (first deny wins).
pub struct CompositeAdmissionController {
    controllers: Vec<Arc<dyn AdmissionController>>,
}

impl CompositeAdmissionController {
    pub fn new(controllers: Vec<Arc<dyn AdmissionController>>) -> Self {
        Self { controllers }
    }
}

impl AdmissionController for CompositeAdmissionController {
    fn acquire(&self, ctx: &AdmissionContext) -> AdmissionDecision {
        let mut children = Vec::new();
        let mut delayed = 0u64;
        for controller in &self.controllers {
            match controller.acquire(ctx) {
                AdmissionDecision::Allowed {
                    lease,
                    rate_delayed_ms,
                } => {
                    delayed = delayed.max(rate_delayed_ms);
                    children.push(*lease);
                }
                denied @ AdmissionDecision::Denied { .. } => {
                    drop(children);
                    return denied;
                }
            }
        }
        let tokens = children.first().map(|l| l.tokens).unwrap_or(0);
        AdmissionDecision::Allowed {
            lease: Box::new(AdmissionLease {
                scope: ctx.scope.clone(),
                tokens,
                inner: Some(LeaseInner {
                    // No local slot; children own their slots.
                    shared: Arc::new(SharedAdmissionState {
                        policy: RateLimitPolicy::default(),
                        state: Mutex::new(BTreeMap::new()),
                        budget: None,
                    }),
                    scope: ctx.scope.clone(),
                    budget: None,
                    children,
                }),
            }),
            rate_delayed_ms: delayed,
        }
    }

    fn apply_provider_feedback(&self, scope: &RateLimitScope, feedback: &ProviderFeedback) {
        for controller in &self.controllers {
            controller.apply_provider_feedback(scope, feedback);
        }
    }
}

fn now_unix_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
