//! Unified `AiGateway` executor — single invoke pipeline with fallback/ledgers.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use forge_module_ai_api::{
    error_codes, AiError, AiFuture, AiGateway, AiStreamFuture, AttemptSummary, CallContext,
    ChatItem, InvocationOutcome, MediaJobFuture, MediaJobHandle, MediaJobStatus, MessageRole,
    ModelInvocation, ModelRequest, ModelResponse, ModelStream, OperationKind, RealtimeFuture,
    RealtimeInvocation, ResolvedInvocation, StreamEvent, Usage,
};
use futures_util::StreamExt;

use crate::adapter::{
    AdapterCall, AdapterCallMeta, AdapterOutcome, AdapterRegistry, AdapterStreamEvent,
    ProviderAdapter,
};
use crate::admission::{
    AdmissionContext, AdmissionController, AdmissionDecision, AdmissionLease, RateLimitScope,
};
use crate::billing::{estimate_cost, settle_cost};
use crate::credential::{CredentialContext, CredentialPool};
use crate::persistence::{
    AttemptRecord, InvocationFinish, InvocationSink, InvocationStart, MediaJobSink, PromptSnapshot,
};
use crate::prompt::{compile_prompt, CompiledPrompt, SharedPromptStore};
use crate::route::{RouteContext, RouteResolveError, RouteResolver};
use crate::snapshot::{ControlPlaneSnapshot, SharedControlPlane};
use crate::{BudgetBook, BudgetBookError, BudgetHold, BudgetLedger, BudgetPolicyRecord};

fn new_invocation_id() -> String {
    format!("inv_{}", uuid::Uuid::new_v4().simple())
}

/// Pick admission policy for a rate-limit scope (Bailian-style: connection global + per-model).
///
/// - Connection → `{connection_id}_rate` if present, else route admission
/// - Deployment → `deploy:{deployment_id}_rate` if present, else unbound (process default)
/// - Credential → route admission when set (key pool shares route/connection budget)
fn scope_policy_id(
    snapshot: &ControlPlaneSnapshot,
    scope: &RateLimitScope,
    route_admission: &Option<String>,
) -> Option<String> {
    let preferred = match scope {
        RateLimitScope::Connection(id) => Some(format!("{id}_rate")),
        RateLimitScope::Deployment(id) => Some(format!("deploy:{id}_rate")),
        RateLimitScope::Credential(_) => None,
    };
    if let Some(id) = preferred.as_ref() {
        if snapshot.admission_policies.by_id.contains_key(id) {
            return preferred;
        }
    }
    match scope {
        RateLimitScope::Deployment(_) => None,
        RateLimitScope::Connection(_) | RateLimitScope::Credential(_) => route_admission.clone(),
    }
}

/// Metering hook for completed invocations (W7-3). Implemented by the host so
/// the gateway stays independent of the usage storage layer.
pub trait UsageRecorder: Send + Sync {
    fn record_invocation(
        &self,
        tenant_product_id: &str,
        event_id: &str,
        tokens: u64,
        occurred_at_unix: u64,
    );
}

pub struct ModelGatewayBuilder {
    control_plane: Option<SharedControlPlane>,
    adapters: Option<AdapterRegistry>,
    credentials: Option<Arc<CredentialPool>>,
    admission: Option<Arc<dyn AdmissionController>>,
    budget: Option<Arc<dyn BudgetLedger>>,
    prompts: Option<SharedPromptStore>,
    invocations: Option<Arc<dyn InvocationSink>>,
    media_jobs: Option<Arc<dyn MediaJobSink>>,
    usage_recorder: Option<Arc<dyn UsageRecorder>>,
}

impl ModelGatewayBuilder {
    pub fn new() -> Self {
        Self {
            control_plane: None,
            adapters: None,
            credentials: None,
            admission: None,
            budget: None,
            prompts: None,
            invocations: None,
            media_jobs: None,
            usage_recorder: None,
        }
    }

    pub fn control_plane(mut self, cp: SharedControlPlane) -> Self {
        self.control_plane = Some(cp);
        self
    }

    pub fn adapters(mut self, adapters: AdapterRegistry) -> Self {
        self.adapters = Some(adapters);
        self
    }

    pub fn credentials(mut self, pool: Arc<CredentialPool>) -> Self {
        self.credentials = Some(pool);
        self
    }

    pub fn admission(mut self, admission: Arc<dyn AdmissionController>) -> Self {
        self.admission = Some(admission);
        self
    }

    pub fn budget(mut self, budget: Arc<dyn BudgetLedger>) -> Self {
        self.budget = Some(budget);
        self
    }

    pub fn prompts(mut self, prompts: SharedPromptStore) -> Self {
        self.prompts = Some(prompts);
        self
    }

    pub fn invocations(mut self, sink: Arc<dyn InvocationSink>) -> Self {
        self.invocations = Some(sink);
        self
    }

    pub fn media_jobs(mut self, sink: Arc<dyn MediaJobSink>) -> Self {
        self.media_jobs = Some(sink);
        self
    }

    /// Optional metering hook; the host injects its usage sink here so this
    /// crate needs no dependency on the runtime usage module.
    pub fn usage_recorder(mut self, recorder: Arc<dyn UsageRecorder>) -> Self {
        self.usage_recorder = Some(recorder);
        self
    }

    pub fn build(self) -> Result<UnifiedModelGateway, AiError> {
        Ok(UnifiedModelGateway {
            control_plane: self.control_plane.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing control_plane")
            })?,
            adapters: Arc::new(
                self.adapters.ok_or_else(|| {
                    AiError::invalid_request("ModelGatewayBuilder missing adapters")
                })?,
            ),
            credentials: self.credentials.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing credentials")
            })?,
            admission: self
                .admission
                .ok_or_else(|| AiError::invalid_request("ModelGatewayBuilder missing admission"))?,
            budget: self.budget,
            prompts: self
                .prompts
                .unwrap_or_else(crate::prompt::shared_prompt_store),
            invocations: self.invocations.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing invocations sink")
            })?,
            media_jobs: self.media_jobs.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing media_jobs sink")
            })?,
            usage_recorder: self.usage_recorder,
        })
    }
}

impl Default for ModelGatewayBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Unified model gateway — the only runtime execution path.
pub struct UnifiedModelGateway {
    control_plane: SharedControlPlane,
    adapters: Arc<AdapterRegistry>,
    credentials: Arc<CredentialPool>,
    admission: Arc<dyn AdmissionController>,
    budget: Option<Arc<dyn BudgetLedger>>,
    prompts: SharedPromptStore,
    invocations: Arc<dyn InvocationSink>,
    media_jobs: Arc<dyn MediaJobSink>,
    usage_recorder: Option<Arc<dyn UsageRecorder>>,
}

struct FinishGuard {
    sink: Arc<dyn InvocationSink>,
    invocation_id: String,
    done: bool,
}

impl FinishGuard {
    fn new(sink: Arc<dyn InvocationSink>, invocation_id: String) -> Self {
        Self {
            sink,
            invocation_id,
            done: false,
        }
    }

    fn complete(&mut self, finish: InvocationFinish) -> Result<(), AiError> {
        self.sink.finish(finish)?;
        self.done = true;
        Ok(())
    }
}

impl Drop for FinishGuard {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let _ = self.sink.finish(InvocationFinish {
            invocation_id: self.invocation_id.clone(),
            status: "cancelled".into(),
            error_code: Some(error_codes::AI_CANCELLED.to_string()),
            cost_micros: 0,
            input_tokens: 0,
            output_tokens: 0,
            media_units: 0,
            finish_reason: None,
        });
    }
}

impl UnifiedModelGateway {
    pub fn builder() -> ModelGatewayBuilder {
        ModelGatewayBuilder::new()
    }

    fn snapshot(&self) -> Arc<ControlPlaneSnapshot> {
        self.control_plane.get()
    }

    async fn invoke_inner(
        &self,
        ctx: CallContext,
        invocation: ModelInvocation,
    ) -> Result<InvocationOutcome, AiError> {
        validate_call_tenant(&ctx)?;
        let snapshot = self.snapshot();
        let operation = invocation.request.operation_kind();
        let resolved = RouteResolver::resolve(
            &snapshot,
            &RouteContext {
                route: invocation.route.clone(),
                request_operation: operation,
                tenant_id: ctx.tenant_id.clone(),
                streaming: false,
            },
        )
        .map_err(map_route_err)?;

        let (prompt_snapshot, compiled) =
            self.compile_prompt_snapshot(&resolved, &invocation.request)?;
        let mut request = invocation.request.clone();
        if let Some(compiled) = &compiled {
            Self::inject_compiled_prompt(&mut request, compiled)?;
        }
        let invocation_id = new_invocation_id();

        self.invocations.start(InvocationStart {
            invocation_id: invocation_id.clone(),
            request_id: ctx.request_id.clone(),
            route: invocation.route.clone(),
            operation,
            control_plane_version: resolved.control_plane_version,
            route_version: resolved.definition_version,
            prompt_snapshot: prompt_snapshot.clone(),
            tenant_id: ctx.tenant_id.clone(),
        })?;

        let mut finish_guard =
            FinishGuard::new(Arc::clone(&self.invocations), invocation_id.clone());

        let estimated_tokens = estimate_tokens(&request);
        let mut budget_hold =
            self.reserve_budget(&ctx, &resolved, &invocation_id, estimated_tokens)?;

        let first_connection = resolved
            .ordered_targets
            .first()
            .map(|t| t.deployment.connection_id.clone())
            .unwrap_or_default();

        let route_admission = resolved.admission.clone();
        let conn_policy = scope_policy_id(
            &snapshot,
            &RateLimitScope::Connection(first_connection.clone()),
            &route_admission,
        );
        let (mut connection_lease, mut connection_delayed) = self.acquire(&AdmissionContext {
            scope: RateLimitScope::Connection(first_connection),
            now_unix_ms: now_unix_ms(),
            estimated_tokens,
            tenant_id: ctx.tenant_id.clone(),
            policy_id: conn_policy,
        })?;

        let mut attempts = Vec::new();
        let mut last_error: Option<AiError> = None;
        let request_tools = chat_tools(&request);

        'targets: for target in &resolved.ordered_targets {
            let mut exclude_credentials = BTreeSet::new();
            let connection_id = &target.deployment.connection_id;

            if let RateLimitScope::Connection(current) = &connection_lease.scope {
                if current != connection_id {
                    connection_lease.release();
                    let acquired = self.acquire(&AdmissionContext {
                        scope: RateLimitScope::Connection(connection_id.clone()),
                        now_unix_ms: now_unix_ms(),
                        estimated_tokens,
                        tenant_id: ctx.tenant_id.clone(),
                        policy_id: scope_policy_id(
                            &snapshot,
                            &RateLimitScope::Connection(connection_id.clone()),
                            &route_admission,
                        ),
                    })?;
                    connection_lease = acquired.0;
                    connection_delayed = acquired.1;
                }
            }

            if !request_tools.is_empty() && !target.deployment.capabilities.tools {
                last_error = Some(AiError::new(
                    error_codes::AI_CAPABILITY_UNSATISFIED,
                    format!(
                        "deployment `{}` lacks tools capability",
                        target.deployment.id
                    ),
                ));
                continue;
            }

            let connection = snapshot.connections.get(connection_id).ok_or_else(|| {
                AiError::invalid_request(format!("unknown connection `{connection_id}`"))
            })?;

            loop {
                let selected = match self
                    .credentials
                    .select(
                        &CredentialContext::new(connection_id.clone(), now_unix_ms())
                            .excluding(exclude_credentials.iter().cloned()),
                    )
                    .await
                {
                    Ok(s) => s,
                    Err(err) => {
                        last_error = Some(err);
                        break;
                    }
                };

                let cred_id = selected.lease.credential_id.clone();
                let (cred_lease, cred_delayed) = match self.acquire(&AdmissionContext {
                    scope: RateLimitScope::Credential(cred_id.clone()),
                    now_unix_ms: now_unix_ms(),
                    estimated_tokens,
                    tenant_id: ctx.tenant_id.clone(),
                    policy_id: scope_policy_id(
                        &snapshot,
                        &RateLimitScope::Credential(cred_id.clone()),
                        &route_admission,
                    ),
                }) {
                    Ok(v) => v,
                    Err(err) => {
                        self.credentials.record_failure(&cred_id, err.code());
                        last_error = Some(err);
                        break;
                    }
                };

                let (dep_lease, dep_delayed) = match self.acquire(&AdmissionContext {
                    scope: RateLimitScope::Deployment(target.deployment.id.clone()),
                    now_unix_ms: now_unix_ms(),
                    estimated_tokens,
                    tenant_id: ctx.tenant_id.clone(),
                    policy_id: scope_policy_id(
                        &snapshot,
                        &RateLimitScope::Deployment(target.deployment.id.clone()),
                        &route_admission,
                    ),
                }) {
                    Ok(v) => v,
                    Err(err) => {
                        self.credentials.record_failure(&cred_id, err.code());
                        last_error = Some(err);
                        break;
                    }
                };

                let rate_delayed_ms = connection_delayed
                    .saturating_add(cred_delayed)
                    .saturating_add(dep_delayed);
                let admission_scope = format!("credential:{cred_id}");
                let admission_decision = if rate_delayed_ms > 0 {
                    "rate_delayed"
                } else {
                    "allowed"
                };

                let adapter = match self.adapters.get(&target.deployment.endpoint.adapter_id) {
                    Ok(a) => a,
                    Err(err) => {
                        self.credentials.record_failure(&cred_id, err.code());
                        last_error = Some(err);
                        break;
                    }
                };
                if !adapter.supports(operation) {
                    exclude_credentials.insert(cred_id.clone());
                    self.credentials.record_failure(
                        &selected.lease.credential_id,
                        error_codes::AI_UNSUPPORTED_OPERATION,
                    );
                    continue;
                }

                let started = Instant::now();
                let call = AdapterCall {
                    connection,
                    deployment: &target.deployment,
                    endpoint: &target.deployment.endpoint,
                    credential: &selected.lease,
                    request: &request,
                    deadline: deadline_from_ctx(&ctx),
                    params: &target.param_overrides,
                    meta: AdapterCallMeta {
                        invocation_id: Some(&invocation_id),
                        tenant_id: ctx.tenant_id.as_deref(),
                        route: Some(&invocation.route),
                        idempotency_key: ctx.idempotency_key.as_deref(),
                    },
                };

                let result = dispatch_operation(adapter.as_ref(), call, operation).await;
                let latency_ms = started.elapsed().as_millis() as u64;

                match result {
                    Ok(DispatchResult::Completed(outcome)) => {
                        self.admission.apply_provider_feedback(
                            &RateLimitScope::Credential(cred_id.clone()),
                            &outcome.feedback,
                        );
                        let cost =
                            settle_cost(&target.deployment.billing, &outcome.usage).unwrap_or(0);
                        self.settle_budget(budget_hold.take(), cost);
                        self.credentials
                            .record_success(&selected.lease.credential_id);

                        let attempt = AttemptRecord {
                            invocation_id: invocation_id.clone(),
                            attempt_index: attempts.len() as u32,
                            deployment_id: target.deployment.id.clone(),
                            credential_id: Some(cred_id.clone()),
                            admission_scope: admission_scope.clone(),
                            admission_decision: admission_decision.into(),
                            rate_delayed_ms,
                            status: "ok".into(),
                            error_code: None,
                            latency_ms,
                            outcome_unknown: false,
                        };
                        self.invocations.record_attempt(attempt)?;
                        attempts.push(AttemptSummary {
                            deployment_id: target.deployment.id.clone(),
                            credential_id: Some(cred_id.clone()),
                            status: "ok".into(),
                            error_code: None,
                            latency_ms,
                            fallback_reason: None,
                            rate_delayed_ms,
                        });

                        let (input_tokens, output_tokens, media_units) =
                            InvocationFinish::usage_fields(&outcome.usage);
                        finish_guard.complete(InvocationFinish {
                            invocation_id: invocation_id.clone(),
                            status: "completed".into(),
                            error_code: None,
                            cost_micros: cost,
                            input_tokens,
                            output_tokens,
                            media_units,
                            finish_reason: outcome.finish_reason.clone(),
                        })?;

                        return Ok(InvocationOutcome::Completed(Box::new(ModelResponse {
                            invocation_id,
                            route: invocation.route,
                            operation,
                            output: outcome.output,
                            resolved: ResolvedInvocation {
                                deployment_id: target.deployment.id.clone(),
                                provider_connection_id: connection_id.clone(),
                                credential_id: Some(cred_id),
                                upstream_model: target.deployment.upstream_model.clone(),
                                protocol: target.deployment.endpoint.adapter_id.clone(),
                                prompt_key: prompt_snapshot.key.clone(),
                                prompt_version: prompt_snapshot.version.clone(),
                                prompt_hash: prompt_snapshot.content_hash.clone(),
                                route_version: resolved.definition_version,
                                control_plane_version: resolved.control_plane_version,
                            },
                            usage: outcome.usage,
                            attempts,
                            finish_reason: outcome.finish_reason,
                        })));
                    }
                    Ok(DispatchResult::Accepted(state)) => {
                        self.media_jobs.create(state.clone())?;
                        self.credentials
                            .record_success(&selected.lease.credential_id);
                        self.invocations.record_attempt(AttemptRecord {
                            invocation_id: invocation_id.clone(),
                            attempt_index: attempts.len() as u32,
                            deployment_id: target.deployment.id.clone(),
                            credential_id: Some(cred_id),
                            admission_scope,
                            admission_decision: admission_decision.into(),
                            rate_delayed_ms,
                            status: "accepted".into(),
                            error_code: None,
                            latency_ms,
                            outcome_unknown: false,
                        })?;
                        finish_guard.complete(InvocationFinish {
                            invocation_id: invocation_id.clone(),
                            status: "accepted".into(),
                            error_code: None,
                            cost_micros: 0,
                            input_tokens: 0,
                            output_tokens: 0,
                            media_units: 0,
                            finish_reason: None,
                        })?;
                        self.release_budget(budget_hold.take());
                        return Ok(InvocationOutcome::Accepted(state.handle));
                    }
                    Err(err) => {
                        let code = err.code();
                        let class = crate::retry::classify_with_idempotency(
                            code,
                            ctx.idempotency_key.as_deref(),
                        );
                        let outcome_unknown = class == crate::retry::RetryClass::OutcomeUnknown;

                        if class == crate::retry::RetryClass::CooldownKey {
                            let until = now_unix_ms().saturating_add(60_000);
                            self.credentials.cool_down(
                                &selected.lease.credential_id,
                                until,
                                Some(code),
                            );
                        }
                        self.credentials
                            .record_failure(&selected.lease.credential_id, code);

                        self.invocations.record_attempt(AttemptRecord {
                            invocation_id: invocation_id.clone(),
                            attempt_index: attempts.len() as u32,
                            deployment_id: target.deployment.id.clone(),
                            credential_id: Some(cred_id.clone()),
                            admission_scope,
                            admission_decision: admission_decision.into(),
                            rate_delayed_ms,
                            status: if outcome_unknown {
                                "outcome_unknown".into()
                            } else {
                                "error".into()
                            },
                            error_code: Some(code.to_string()),
                            latency_ms,
                            outcome_unknown,
                        })?;
                        let fallback_reason = match class {
                            crate::retry::RetryClass::CooldownKey => Some("rate_limited".into()),
                            crate::retry::RetryClass::RetryNextDeployment => {
                                Some("deployment_unavailable".into())
                            }
                            crate::retry::RetryClass::RetrySameKey => {
                                Some("credential_auth".into())
                            }
                            _ => None,
                        };
                        attempts.push(AttemptSummary {
                            deployment_id: target.deployment.id.clone(),
                            credential_id: Some(cred_id.clone()),
                            status: if outcome_unknown {
                                "outcome_unknown".into()
                            } else {
                                "error".into()
                            },
                            error_code: Some(code.to_string()),
                            latency_ms,
                            fallback_reason,
                            rate_delayed_ms,
                        });

                        last_error = Some(err);
                        match class {
                            crate::retry::RetryClass::RetrySameKey
                            | crate::retry::RetryClass::CooldownKey => {
                                exclude_credentials.insert(cred_id);
                                drop(dep_lease);
                                drop(cred_lease);
                                continue;
                            }
                            crate::retry::RetryClass::RetryNextDeployment => {
                                drop(dep_lease);
                                drop(cred_lease);
                                continue 'targets;
                            }
                            crate::retry::RetryClass::OutcomeUnknown
                            | crate::retry::RetryClass::Terminal => {
                                break 'targets;
                            }
                        }
                    }
                }
            }
        }

        self.release_budget(budget_hold.take());

        let err = last_error.unwrap_or_else(|| {
            AiError::new(
                error_codes::AI_NO_ELIGIBLE_DEPLOYMENT,
                format!("no eligible deployment for route `{}`", invocation.route),
            )
        });
        let finish_status = if crate::retry::classify_provider_error(err.code())
            == crate::retry::RetryClass::OutcomeUnknown
        {
            "outcome_unknown"
        } else {
            "failed"
        };
        finish_guard.complete(InvocationFinish {
            invocation_id,
            status: finish_status.into(),
            error_code: Some(err.code().to_string()),
            cost_micros: 0,
            input_tokens: 0,
            output_tokens: 0,
            media_units: 0,
            finish_reason: None,
        })?;
        Err(err)
    }

    /// Every active policy containing the call: route, tenant, then platform.
    /// The route binding must itself be active and scope-compatible.
    fn applicable_budget_policies(
        &self,
        tenant_id: Option<&str>,
        route_key: &str,
        bound_policy_id: Option<&str>,
    ) -> Result<Vec<BudgetPolicyRecord>, AiError> {
        let snapshot = self.snapshot();
        let mut policies = snapshot.budget_policies.applicable(tenant_id, route_key);
        if let Some(bound) = bound_policy_id {
            if !policies.iter().any(|policy| policy.id == bound) {
                let Some(policy) = snapshot.budget_policies.by_id.get(bound) else {
                    return Err(AiError::new(
                        error_codes::AI_BUDGET_UNAVAILABLE,
                        format!("route binds unknown budget policy `{bound}`"),
                    ));
                };
                if policy.is_active() && !policy.scope.matches(tenant_id, route_key) {
                    return Err(AiError::new(
                        error_codes::AI_BUDGET_EXCEEDED,
                        format!("budget policy `{bound}` does not cover this tenant/route"),
                    ));
                }
                if policy.is_active() {
                    policies.insert(0, policy.clone());
                }
            }
        }
        Ok(policies)
    }

    /// Worst-case cost across eligible targets; the hold covers a fallback.
    fn estimate_budget_micros(
        resolved: &crate::route::ResolvedRoute,
        estimated_tokens: u64,
    ) -> u64 {
        resolved
            .ordered_targets
            .iter()
            .map(|target| {
                let usage = Usage {
                    input_tokens: estimated_tokens,
                    output_tokens: estimated_tokens / 2,
                    ..Usage::default()
                };
                estimate_cost(&target.deployment.billing, &usage)
                    .unwrap_or(1)
                    .max(1)
            })
            .max()
            .unwrap_or(1)
    }

    fn reserve_budget(
        &self,
        ctx: &CallContext,
        resolved: &crate::route::ResolvedRoute,
        request_id: &str,
        estimated_tokens: u64,
    ) -> Result<Option<BudgetHold>, AiError> {
        let Some(ledger) = self.budget.as_ref() else {
            return Ok(None);
        };
        let policies = self.applicable_budget_policies(
            ctx.tenant_id.as_deref(),
            resolved.route_key.as_str(),
            resolved.budget_policy_id.as_deref(),
        )?;
        if policies.is_empty() {
            // Tenant-scoped traffic is never uncapped: a tenant call without a
            // matching platform/tenant/route policy fails before provider I/O.
            if let Some(tenant) = ctx.tenant_id.as_deref() {
                return Err(AiError::new(
                    error_codes::AI_BUDGET_EXCEEDED,
                    format!("tenant `{tenant}` has no applicable budget policy"),
                ));
            }
            return Ok(None);
        }
        let estimated_micros = Self::estimate_budget_micros(resolved, estimated_tokens);
        BudgetBook::new(ledger.as_ref())
            .reserve(&policies, request_id, estimated_micros, now_unix_ms())
            .map(Some)
            .map_err(map_budget_err)
    }

    fn settle_budget(&self, hold: Option<BudgetHold>, actual_micros: u64) {
        let (Some(ledger), Some(hold)) = (self.budget.as_ref(), hold) else {
            return;
        };
        if let Err(err) =
            BudgetBook::new(ledger.as_ref()).settle(&hold, actual_micros, now_unix_ms())
        {
            tracing::warn!(error = %err, "budget settle failed after completed call");
        }
    }

    fn release_budget(&self, hold: Option<BudgetHold>) {
        if let (Some(ledger), Some(hold)) = (self.budget.as_ref(), hold) {
            BudgetBook::new(ledger.as_ref()).release(&hold);
        }
    }

    fn acquire(&self, ctx: &AdmissionContext) -> Result<(AdmissionLease, u64), AiError> {
        match self.admission.acquire(ctx) {
            AdmissionDecision::Allowed {
                lease,
                rate_delayed_ms,
            } => Ok((*lease, rate_delayed_ms)),
            AdmissionDecision::Denied { code, message, .. } => Err(AiError::new(code, message)),
        }
    }

    fn compile_prompt_snapshot(
        &self,
        resolved: &crate::route::ResolvedRoute,
        request: &ModelRequest,
    ) -> Result<(PromptSnapshot, Option<CompiledPrompt>), AiError> {
        let Some(binding) = resolved.prompt_binding.as_ref() else {
            return Ok((
                PromptSnapshot {
                    key: None,
                    version: None,
                    content_hash: None,
                },
                None,
            ));
        };
        let vars = match request {
            ModelRequest::Chat(chat) => &chat.prompt_vars,
            _ => {
                return Err(AiError::new(
                    error_codes::AI_PROMPT_VALIDATION_FAILED,
                    "prompt binding requires a chat request",
                ));
            }
        };
        let store = self.prompts.read().map_err(|_| {
            AiError::new(
                error_codes::AI_PROMPT_VALIDATION_FAILED,
                "prompt store lock poisoned",
            )
        })?;
        let compiled = compile_prompt(&store, binding, vars, None)?;
        if compiled.content_hash.trim().is_empty() {
            return Err(AiError::new(
                error_codes::AI_PROMPT_VALIDATION_FAILED,
                format!(
                    "prompt `{}@{}` has empty content_hash",
                    compiled.key, compiled.version
                ),
            ));
        }
        Ok((
            PromptSnapshot {
                key: Some(compiled.key.clone()),
                version: Some(compiled.version.clone()),
                content_hash: Some(compiled.content_hash.clone()),
            },
            Some(compiled),
        ))
    }

    fn inject_compiled_prompt(
        request: &mut ModelRequest,
        compiled: &CompiledPrompt,
    ) -> Result<(), AiError> {
        let ModelRequest::Chat(chat) = request else {
            return Err(AiError::new(
                error_codes::AI_PROMPT_VALIDATION_FAILED,
                "prompt injection requires a chat request",
            ));
        };
        let trailing: Vec<_> = chat
            .items
            .iter()
            .filter(|item| {
                !matches!(
                    item,
                    ChatItem::Message {
                        role: MessageRole::System,
                        ..
                    }
                )
            })
            .cloned()
            .collect();
        chat.items = compiled.items.clone();
        chat.items.extend(trailing);
        if let Some(schema) = &compiled.output_schema {
            if chat.params.response_schema.is_none() {
                chat.params.response_schema = Some(schema.clone());
            }
        }
        // Never forward template vars to providers.
        chat.prompt_vars.clear();
        Ok(())
    }

    async fn stream_inner(
        &self,
        ctx: CallContext,
        invocation: ModelInvocation,
    ) -> Result<ModelStream, AiError> {
        validate_call_tenant(&ctx)?;
        let snapshot = self.snapshot();
        let operation = invocation.request.operation_kind();
        if operation != OperationKind::Chat {
            return Err(AiError::unsupported_operation(operation));
        }
        let resolved = RouteResolver::resolve(
            &snapshot,
            &RouteContext {
                route: invocation.route.clone(),
                request_operation: operation,
                tenant_id: ctx.tenant_id.clone(),
                streaming: true,
            },
        )
        .map_err(map_route_err)?;

        let (prompt_snapshot, compiled) =
            self.compile_prompt_snapshot(&resolved, &invocation.request)?;
        let mut request = invocation.request.clone();
        if let Some(compiled) = &compiled {
            Self::inject_compiled_prompt(&mut request, compiled)?;
        }
        let invocation_id = new_invocation_id();

        self.invocations.start(InvocationStart {
            invocation_id: invocation_id.clone(),
            request_id: ctx.request_id.clone(),
            route: invocation.route.clone(),
            operation,
            control_plane_version: resolved.control_plane_version,
            route_version: resolved.definition_version,
            prompt_snapshot: prompt_snapshot.clone(),
            tenant_id: ctx.tenant_id.clone(),
        })?;

        let mut finish_guard =
            FinishGuard::new(Arc::clone(&self.invocations), invocation_id.clone());

        let estimated_tokens = estimate_tokens(&request);
        let mut budget_hold =
            self.reserve_budget(&ctx, &resolved, &invocation_id, estimated_tokens)?;

        let first_connection = resolved
            .ordered_targets
            .first()
            .map(|t| t.deployment.connection_id.clone())
            .unwrap_or_default();
        let route_admission = resolved.admission.clone();
        let (mut connection_lease, mut connection_delayed) = self.acquire(&AdmissionContext {
            scope: RateLimitScope::Connection(first_connection.clone()),
            now_unix_ms: now_unix_ms(),
            estimated_tokens,
            tenant_id: ctx.tenant_id.clone(),
            policy_id: scope_policy_id(
                &snapshot,
                &RateLimitScope::Connection(first_connection),
                &route_admission,
            ),
        })?;

        let request_tools = chat_tools(&request);
        let mut last_error: Option<AiError> = None;
        let mut attempt_index = 0u32;

        'stream_targets: for target in &resolved.ordered_targets {
            if !target.deployment.capabilities.streaming {
                last_error = Some(AiError::new(
                    error_codes::AI_CAPABILITY_UNSATISFIED,
                    format!(
                        "deployment `{}` does not support streaming",
                        target.deployment.id
                    ),
                ));
                continue;
            }
            if !request_tools.is_empty() && !target.deployment.capabilities.tools {
                last_error = Some(AiError::new(
                    error_codes::AI_CAPABILITY_UNSATISFIED,
                    format!(
                        "deployment `{}` lacks tools capability",
                        target.deployment.id
                    ),
                ));
                continue;
            }

            let connection_id = &target.deployment.connection_id;
            if let RateLimitScope::Connection(current) = &connection_lease.scope {
                if current != connection_id {
                    connection_lease.release();
                    let acquired = self.acquire(&AdmissionContext {
                        scope: RateLimitScope::Connection(connection_id.clone()),
                        now_unix_ms: now_unix_ms(),
                        estimated_tokens,
                        tenant_id: ctx.tenant_id.clone(),
                        policy_id: scope_policy_id(
                            &snapshot,
                            &RateLimitScope::Connection(connection_id.clone()),
                            &route_admission,
                        ),
                    })?;
                    connection_lease = acquired.0;
                    connection_delayed = acquired.1;
                }
            }

            let connection = snapshot.connections.get(connection_id).ok_or_else(|| {
                AiError::invalid_request(format!("unknown connection `{connection_id}`"))
            })?;

            let mut exclude_credentials = BTreeSet::new();
            loop {
                let selected = match self
                    .credentials
                    .select(
                        &CredentialContext::new(connection_id.clone(), now_unix_ms())
                            .excluding(exclude_credentials.iter().cloned()),
                    )
                    .await
                {
                    Ok(s) => s,
                    Err(err) => {
                        last_error = Some(err);
                        break;
                    }
                };
                let cred_id = selected.lease.credential_id.clone();
                let (cred_lease, cred_delayed) = match self.acquire(&AdmissionContext {
                    scope: RateLimitScope::Credential(cred_id.clone()),
                    now_unix_ms: now_unix_ms(),
                    estimated_tokens,
                    tenant_id: ctx.tenant_id.clone(),
                    policy_id: scope_policy_id(
                        &snapshot,
                        &RateLimitScope::Credential(cred_id.clone()),
                        &route_admission,
                    ),
                }) {
                    Ok(v) => v,
                    Err(err) => {
                        self.credentials.record_failure(&cred_id, err.code());
                        last_error = Some(err);
                        break;
                    }
                };
                let (dep_lease, dep_delayed) = match self.acquire(&AdmissionContext {
                    scope: RateLimitScope::Deployment(target.deployment.id.clone()),
                    now_unix_ms: now_unix_ms(),
                    estimated_tokens,
                    tenant_id: ctx.tenant_id.clone(),
                    policy_id: scope_policy_id(
                        &snapshot,
                        &RateLimitScope::Deployment(target.deployment.id.clone()),
                        &route_admission,
                    ),
                }) {
                    Ok(v) => v,
                    Err(err) => {
                        self.credentials.record_failure(&cred_id, err.code());
                        last_error = Some(err);
                        break;
                    }
                };

                let rate_delayed_ms = connection_delayed
                    .saturating_add(cred_delayed)
                    .saturating_add(dep_delayed);
                let admission_scope = format!("credential:{cred_id}");
                let admission_decision = if rate_delayed_ms > 0 {
                    "rate_delayed"
                } else {
                    "allowed"
                };

                let adapter = match self.adapters.get(&target.deployment.endpoint.adapter_id) {
                    Ok(a) => a,
                    Err(err) => {
                        self.credentials.record_failure(&cred_id, err.code());
                        last_error = Some(err);
                        break;
                    }
                };

                let started = Instant::now();
                let call = AdapterCall {
                    connection,
                    deployment: &target.deployment,
                    endpoint: &target.deployment.endpoint,
                    credential: &selected.lease,
                    request: &request,
                    deadline: deadline_from_ctx(&ctx),
                    params: &target.param_overrides,
                    meta: AdapterCallMeta {
                        invocation_id: Some(&invocation_id),
                        tenant_id: ctx.tenant_id.as_deref(),
                        route: Some(&invocation.route),
                        idempotency_key: ctx.idempotency_key.as_deref(),
                    },
                };

                match adapter.stream(call).await {
                    Ok(adapter_stream) => {
                        self.credentials.record_success(&cred_id);
                        let session = StreamSession {
                            finish: finish_guard,
                            invocations: Arc::clone(&self.invocations),
                            credentials: Arc::clone(&self.credentials),
                            admission: Arc::clone(&self.admission),
                            budget: self.budget.clone(),
                            budget_hold: budget_hold.take(),
                            _connection_lease: connection_lease,
                            _cred_lease: cred_lease,
                            _dep_lease: dep_lease,
                            invocation_id: invocation_id.clone(),
                            route: invocation.route.clone(),
                            deployment: target.deployment.clone(),
                            connection_id: connection_id.clone(),
                            cred_id: cred_id.clone(),
                            prompt_snapshot,
                            control_plane_version: resolved.control_plane_version,
                            route_version: resolved.definition_version,
                            attempt_index,
                            admission_scope,
                            admission_decision: admission_decision.into(),
                            rate_delayed_ms,
                            started,
                            tenant_product_id: ctx.tenant_product_id.clone(),
                            usage_recorder: self.usage_recorder.clone(),
                            emitted: false,
                            finalized: false,
                        };
                        return Ok(governed_adapter_stream(adapter_stream, session));
                    }
                    Err(err) => {
                        let code = err.code();
                        let class = crate::retry::classify_with_idempotency(
                            code,
                            ctx.idempotency_key.as_deref(),
                        );
                        let outcome_unknown = class == crate::retry::RetryClass::OutcomeUnknown;
                        if class == crate::retry::RetryClass::CooldownKey {
                            let until = now_unix_ms().saturating_add(60_000);
                            self.credentials.cool_down(&cred_id, until, Some(code));
                        }
                        self.credentials.record_failure(&cred_id, code);
                        let _ = self.invocations.record_attempt(AttemptRecord {
                            invocation_id: invocation_id.clone(),
                            attempt_index,
                            deployment_id: target.deployment.id.clone(),
                            credential_id: Some(cred_id.clone()),
                            admission_scope,
                            admission_decision: admission_decision.into(),
                            rate_delayed_ms,
                            status: if outcome_unknown {
                                "outcome_unknown".into()
                            } else {
                                "error".into()
                            },
                            error_code: Some(code.to_string()),
                            latency_ms: started.elapsed().as_millis() as u64,
                            outcome_unknown,
                        });
                        attempt_index = attempt_index.saturating_add(1);
                        last_error = Some(err);
                        match class {
                            crate::retry::RetryClass::RetrySameKey
                            | crate::retry::RetryClass::CooldownKey => {
                                exclude_credentials.insert(cred_id);
                                drop(dep_lease);
                                drop(cred_lease);
                                continue;
                            }
                            crate::retry::RetryClass::RetryNextDeployment => {
                                drop(dep_lease);
                                drop(cred_lease);
                                continue 'stream_targets;
                            }
                            crate::retry::RetryClass::OutcomeUnknown
                            | crate::retry::RetryClass::Terminal => {
                                break 'stream_targets;
                            }
                        }
                    }
                }
            }
        }

        self.release_budget(budget_hold.take());
        let err = last_error.unwrap_or_else(|| {
            AiError::new(
                error_codes::AI_NO_ELIGIBLE_DEPLOYMENT,
                format!(
                    "no stream-capable deployment for route `{}`",
                    invocation.route
                ),
            )
        });
        let finish_status = if crate::retry::classify_provider_error(err.code())
            == crate::retry::RetryClass::OutcomeUnknown
        {
            "outcome_unknown"
        } else {
            "failed"
        };
        finish_guard.complete(InvocationFinish {
            invocation_id,
            status: finish_status.into(),
            error_code: Some(err.code().to_string()),
            cost_micros: 0,
            input_tokens: 0,
            output_tokens: 0,
            media_units: 0,
            finish_reason: None,
        })?;
        Err(err)
    }
}

impl AiGateway for UnifiedModelGateway {
    fn invoke<'a>(&'a self, ctx: CallContext, invocation: ModelInvocation) -> AiFuture<'a> {
        Box::pin(async move { self.invoke_inner(ctx, invocation).await })
    }

    fn stream<'a>(&'a self, ctx: CallContext, invocation: ModelInvocation) -> AiStreamFuture<'a> {
        Box::pin(async move { self.stream_inner(ctx, invocation).await })
    }

    fn open_realtime<'a>(
        &'a self,
        ctx: CallContext,
        invocation: RealtimeInvocation,
    ) -> RealtimeFuture<'a> {
        Box::pin(async move {
            let snapshot = self.snapshot();
            let resolved = RouteResolver::resolve(
                &snapshot,
                &RouteContext {
                    route: invocation.route.clone(),
                    request_operation: OperationKind::Realtime,
                    tenant_id: ctx.tenant_id.clone(),
                    streaming: false,
                },
            )
            .map_err(map_route_err)?;
            let target = resolved.ordered_targets.first().ok_or_else(|| {
                AiError::new(
                    error_codes::AI_NO_ELIGIBLE_DEPLOYMENT,
                    "no realtime deployment",
                )
            })?;
            let connection = snapshot
                .connections
                .get(&target.deployment.connection_id)
                .ok_or_else(|| AiError::invalid_request("unknown connection"))?;
            let sticky = format!("rt:{}:{}", invocation.route, ctx.request_id);
            let selected = self
                .credentials
                .select(
                    &CredentialContext::new(target.deployment.connection_id.clone(), now_unix_ms())
                        .with_sticky(sticky),
                )
                .await?;
            let adapter = self.adapters.get(&target.deployment.endpoint.adapter_id)?;
            let session = adapter
                .open_realtime(
                    connection,
                    &target.deployment,
                    &selected.lease,
                    &invocation.request,
                )
                .await?;
            self.credentials
                .record_success(&selected.lease.credential_id);
            Ok(session)
        })
    }

    fn poll_media<'a>(&'a self, ctx: CallContext, handle: MediaJobHandle) -> MediaJobFuture<'a> {
        Box::pin(async move {
            validate_call_tenant(&ctx)?;
            if let Some(tenant) = &handle.tenant_id {
                forge_kernel::core::validate_tenant_id(tenant)
                    .map_err(|_| AiError::invalid_request("tenant_invalid"))?;
            }
            if ctx.tenant_id != handle.tenant_id {
                return Err(AiError::invalid_request(
                    "media job handle tenant/route mismatch",
                ));
            }
            let current = self.media_jobs.get(&handle)?;
            if matches!(
                current.status,
                MediaJobStatus::Completed | MediaJobStatus::Failed | MediaJobStatus::Cancelled
            ) {
                return Ok(current);
            }

            let snapshot = self.snapshot();
            let route_def = snapshot
                .routes
                .by_tenant
                .get(handle.tenant_id.as_deref().unwrap_or(""))
                .and_then(|m| m.get(handle.route.as_str()))
                .or_else(|| snapshot.routes.global.get(handle.route.as_str()));

            let polled = if let Some(definition) = route_def {
                match RouteResolver::resolve(
                    &snapshot,
                    &RouteContext {
                        route: handle.route.clone(),
                        request_operation: definition.operation,
                        tenant_id: handle.tenant_id.clone(),
                        streaming: false,
                    },
                ) {
                    Ok(resolved) => {
                        let mut last_err = None;
                        let mut next = None;
                        for target in &resolved.ordered_targets {
                            let Ok(adapter) =
                                self.adapters.get(&target.deployment.endpoint.adapter_id)
                            else {
                                continue;
                            };
                            match adapter.poll_media(&handle).await {
                                Ok(state) => {
                                    next = Some(state);
                                    break;
                                }
                                Err(err) => last_err = Some(err),
                            }
                        }
                        match next {
                            Some(state) => state,
                            None => {
                                if let Some(err) = last_err {
                                    return Err(err);
                                }
                                current.clone()
                            }
                        }
                    }
                    Err(_) => {
                        // Route may have changed; try any media-capable adapter.
                        poll_via_any_media_adapter(&self.adapters, &handle, current.clone()).await?
                    }
                }
            } else {
                poll_via_any_media_adapter(&self.adapters, &handle, current.clone()).await?
            };

            if polled != current {
                self.media_jobs.update(polled.clone())?;
            }

            if matches!(
                polled.status,
                MediaJobStatus::Completed | MediaJobStatus::Failed | MediaJobStatus::Cancelled
            ) {
                let status = match polled.status {
                    MediaJobStatus::Completed => "completed",
                    MediaJobStatus::Failed => "failed",
                    MediaJobStatus::Cancelled => "cancelled",
                    _ => "completed",
                };
                // Usage is not carried on MediaJobState yet — settle cost stays 0 until adapters
                // report units on poll. Still move the invocation out of `accepted`.
                let _ = self.invocations.finish(InvocationFinish {
                    invocation_id: handle.invocation_id.clone(),
                    status: status.into(),
                    error_code: polled.error_code.clone(),
                    cost_micros: 0,
                    input_tokens: 0,
                    output_tokens: 0,
                    media_units: 0,
                    finish_reason: Some(status.into()),
                });
            }

            Ok(polled)
        })
    }
}

async fn poll_via_any_media_adapter(
    adapters: &AdapterRegistry,
    handle: &MediaJobHandle,
    current: forge_module_ai_api::MediaJobState,
) -> Result<forge_module_ai_api::MediaJobState, AiError> {
    let mut last_err = None;
    for adapter in adapters.iter() {
        if !adapter.supports(OperationKind::VideoGeneration) {
            continue;
        }
        match adapter.poll_media(handle).await {
            Ok(state) => return Ok(state),
            Err(err) => last_err = Some(err),
        }
    }
    if let Some(err) = last_err {
        return Err(err);
    }
    Ok(current)
}

enum DispatchResult {
    Completed(AdapterOutcome),
    Accepted(forge_module_ai_api::MediaJobState),
}

async fn dispatch_operation(
    adapter: &dyn ProviderAdapter,
    call: AdapterCall<'_>,
    operation: OperationKind,
) -> Result<DispatchResult, AiError> {
    match operation {
        OperationKind::VideoGeneration => {
            let state = adapter.start_media(call).await?;
            Ok(DispatchResult::Accepted(state))
        }
        _ => {
            let outcome = adapter.invoke(call).await?;
            Ok(DispatchResult::Completed(outcome))
        }
    }
}

struct StreamSession {
    finish: FinishGuard,
    invocations: Arc<dyn InvocationSink>,
    credentials: Arc<CredentialPool>,
    admission: Arc<dyn AdmissionController>,
    budget: Option<Arc<dyn BudgetLedger>>,
    budget_hold: Option<BudgetHold>,
    _connection_lease: AdmissionLease,
    _cred_lease: AdmissionLease,
    _dep_lease: AdmissionLease,
    invocation_id: String,
    route: forge_module_ai_api::RouteKey,
    deployment: crate::snapshot::ModelDeployment,
    connection_id: String,
    cred_id: String,
    prompt_snapshot: PromptSnapshot,
    control_plane_version: u64,
    route_version: u64,
    attempt_index: u32,
    admission_scope: String,
    admission_decision: String,
    rate_delayed_ms: u64,
    started: Instant,
    tenant_product_id: Option<String>,
    usage_recorder: Option<Arc<dyn UsageRecorder>>,
    emitted: bool,
    finalized: bool,
}

impl StreamSession {
    fn mark_emitted(&mut self) {
        self.emitted = true;
    }

    fn settle_hold(&mut self, actual_micros: u64) {
        let (Some(ledger), Some(hold)) = (self.budget.as_ref(), self.budget_hold.take()) else {
            return;
        };
        if let Err(err) =
            BudgetBook::new(ledger.as_ref()).settle(&hold, actual_micros, now_unix_ms())
        {
            tracing::warn!(error = %err, "budget settle failed after stream completion");
        }
    }

    fn release_hold(&mut self) {
        if let (Some(ledger), Some(hold)) = (self.budget.as_ref(), self.budget_hold.take()) {
            BudgetBook::new(ledger.as_ref()).release(&hold);
        }
    }

    fn finalize_completed(
        &mut self,
        output: forge_module_ai_api::ModelOutput,
        usage: Usage,
        feedback: forge_module_ai_api::ProviderFeedback,
        finish_reason: Option<String>,
    ) -> Result<ModelResponse, AiError> {
        if self.finalized {
            return Err(AiError::invalid_request("stream already finalized"));
        }
        self.admission
            .apply_provider_feedback(&RateLimitScope::Credential(self.cred_id.clone()), &feedback);
        let cost = settle_cost(&self.deployment.billing, &usage).unwrap_or(0);
        self.settle_hold(cost);
        self.credentials.record_success(&self.cred_id);
        let latency_ms = self.started.elapsed().as_millis() as u64;
        self.invocations.record_attempt(AttemptRecord {
            invocation_id: self.invocation_id.clone(),
            attempt_index: self.attempt_index,
            deployment_id: self.deployment.id.clone(),
            credential_id: Some(self.cred_id.clone()),
            admission_scope: self.admission_scope.clone(),
            admission_decision: self.admission_decision.clone(),
            rate_delayed_ms: self.rate_delayed_ms,
            status: "ok".into(),
            error_code: None,
            latency_ms,
            outcome_unknown: false,
        })?;
        let (input_tokens, output_tokens, media_units) = InvocationFinish::usage_fields(&usage);
        if let (Some(recorder), Some(tenant_product_id)) = (
            self.usage_recorder.as_ref(),
            self.tenant_product_id.as_deref(),
        ) {
            let tokens = input_tokens.saturating_add(output_tokens);
            if tokens > 0 {
                recorder.record_invocation(
                    tenant_product_id,
                    &format!("ai.invocation.{}", self.invocation_id),
                    tokens,
                    now_unix_ms() / 1000,
                );
            }
        }
        self.finish.complete(InvocationFinish {
            invocation_id: self.invocation_id.clone(),
            status: "completed".into(),
            error_code: None,
            cost_micros: cost,
            input_tokens,
            output_tokens,
            media_units,
            finish_reason: finish_reason.clone(),
        })?;
        self.finalized = true;
        Ok(ModelResponse {
            invocation_id: self.invocation_id.clone(),
            route: self.route.clone(),
            operation: OperationKind::Chat,
            output,
            resolved: ResolvedInvocation {
                deployment_id: self.deployment.id.clone(),
                provider_connection_id: self.connection_id.clone(),
                credential_id: Some(self.cred_id.clone()),
                upstream_model: self.deployment.upstream_model.clone(),
                protocol: self.deployment.endpoint.adapter_id.clone(),
                prompt_key: self.prompt_snapshot.key.clone(),
                prompt_version: self.prompt_snapshot.version.clone(),
                prompt_hash: self.prompt_snapshot.content_hash.clone(),
                route_version: self.route_version,
                control_plane_version: self.control_plane_version,
            },
            usage,
            attempts: vec![AttemptSummary {
                deployment_id: self.deployment.id.clone(),
                credential_id: Some(self.cred_id.clone()),
                status: "ok".into(),
                error_code: None,
                latency_ms,
                fallback_reason: None,
                rate_delayed_ms: self.rate_delayed_ms,
            }],
            finish_reason,
        })
    }

    fn finalize_failed(&mut self, code: &str, outcome_unknown: bool) {
        if self.finalized {
            return;
        }
        let latency_ms = self.started.elapsed().as_millis() as u64;
        let _ = self.invocations.record_attempt(AttemptRecord {
            invocation_id: self.invocation_id.clone(),
            attempt_index: self.attempt_index,
            deployment_id: self.deployment.id.clone(),
            credential_id: Some(self.cred_id.clone()),
            admission_scope: self.admission_scope.clone(),
            admission_decision: self.admission_decision.clone(),
            rate_delayed_ms: self.rate_delayed_ms,
            status: if outcome_unknown {
                "outcome_unknown".into()
            } else {
                "error".into()
            },
            error_code: Some(code.to_string()),
            latency_ms,
            outcome_unknown,
        });
        // Incomplete stream with prior output: retain budget reservation for reconcile.
        if self.emitted {
            let _ = self.budget_hold.take();
        } else {
            self.release_hold();
        }
        let status = if outcome_unknown {
            "outcome_unknown"
        } else if self.emitted {
            "failed"
        } else {
            "cancelled"
        };
        let _ = self.finish.complete(InvocationFinish {
            invocation_id: self.invocation_id.clone(),
            status: status.into(),
            error_code: Some(code.to_string()),
            cost_micros: 0,
            input_tokens: 0,
            output_tokens: 0,
            media_units: 0,
            finish_reason: None,
        });
        self.finalized = true;
    }
}

impl Drop for StreamSession {
    fn drop(&mut self) {
        if self.finalized {
            return;
        }
        let code = if self.emitted {
            error_codes::AI_OUTCOME_UNKNOWN
        } else {
            error_codes::AI_CANCELLED
        };
        self.finalize_failed(code, self.emitted);
    }
}

fn governed_adapter_stream(
    adapter_stream: crate::adapter::AdapterEventStream,
    session: StreamSession,
) -> ModelStream {
    Box::pin(futures_util::stream::unfold(
        (adapter_stream, Some(session), false),
        move |(mut stream, mut session, done)| async move {
            if done {
                return None;
            }
            match stream.next().await {
                None => {
                    if let Some(mut s) = session.take() {
                        s.finalize_failed(error_codes::AI_OUTCOME_UNKNOWN, s.emitted);
                    }
                    None
                }
                Some(Ok(AdapterStreamEvent::TextDelta { text })) => {
                    if let Some(s) = session.as_mut() {
                        s.mark_emitted();
                    }
                    Some((
                        Ok(StreamEvent::TextDelta { text }),
                        (stream, session, false),
                    ))
                }
                Some(Ok(AdapterStreamEvent::ToolCallDelta {
                    call_id,
                    name,
                    arguments_delta,
                })) => {
                    if let Some(s) = session.as_mut() {
                        s.mark_emitted();
                    }
                    Some((
                        Ok(StreamEvent::ToolCallDelta {
                            call_id,
                            name,
                            arguments_delta,
                        }),
                        (stream, session, false),
                    ))
                }
                Some(Ok(AdapterStreamEvent::Error { code, message })) => {
                    if let Some(mut s) = session.take() {
                        let unknown = s.emitted;
                        s.finalize_failed(&code, unknown);
                    }
                    Some((
                        Ok(StreamEvent::Error { code, message }),
                        (stream, None, true),
                    ))
                }
                Some(Ok(AdapterStreamEvent::Completed {
                    output,
                    usage,
                    feedback,
                    finish_reason,
                    ..
                })) => {
                    let response = match session.take() {
                        Some(mut s) => {
                            match s.finalize_completed(*output, usage, feedback, finish_reason) {
                                Ok(r) => Ok(StreamEvent::Completed {
                                    response: Box::new(r),
                                }),
                                Err(err) => Err(err),
                            }
                        }
                        None => Err(AiError::invalid_request("stream session missing")),
                    };
                    Some((response, (stream, None, true)))
                }
                Some(Err(err)) => {
                    if let Some(mut s) = session.take() {
                        let unknown = s.emitted;
                        s.finalize_failed(err.code(), unknown);
                    }
                    Some((Err(err), (stream, None, true)))
                }
            }
        },
    ))
}

fn validate_call_tenant(ctx: &CallContext) -> Result<(), AiError> {
    if let Some(tenant) = &ctx.tenant_id {
        forge_kernel::core::validate_tenant_id(tenant)
            .map_err(|_| AiError::invalid_request("tenant_invalid"))?;
    }
    Ok(())
}

fn map_budget_err(err: BudgetBookError) -> AiError {
    match err {
        BudgetBookError::Denied(deny) => AiError::new(
            error_codes::AI_BUDGET_EXCEEDED,
            format!(
                "budget policy `{}` denied the call (limit={}, spent={}, reserved={}, requested={})",
                deny.policy_id,
                deny.limit_micros,
                deny.spent_micros,
                deny.reserved_micros,
                deny.estimated_micros
            ),
        ),
        BudgetBookError::Ledger(err) => AiError::new(
            error_codes::AI_BUDGET_UNAVAILABLE,
            format!("budget ledger unavailable: {err}"),
        ),
    }
}

fn map_route_err(err: RouteResolveError) -> AiError {
    match err {
        RouteResolveError::Ai(e) => e,
        RouteResolveError::NoEligible(route) => AiError::new(
            error_codes::AI_NO_ELIGIBLE_DEPLOYMENT,
            format!("no eligible deployment for route `{route}`"),
        ),
    }
}

fn chat_tools(request: &ModelRequest) -> &[forge_module_ai_api::ToolSpec] {
    match request {
        ModelRequest::Chat(chat) => &chat.tools,
        _ => &[],
    }
}

fn estimate_tokens(request: &ModelRequest) -> u64 {
    match request {
        ModelRequest::Chat(chat) => {
            let bytes: usize = chat
                .items
                .iter()
                .map(|item| format!("{item:?}").len())
                .sum();
            (bytes / 4).max(1) as u64
        }
        ModelRequest::Embedding(req) => {
            req.texts.iter().map(|t| t.len() / 4).sum::<usize>().max(1) as u64
        }
        _ => 1,
    }
}

fn deadline_from_ctx(ctx: &CallContext) -> Option<std::time::Duration> {
    let deadline = ctx.deadline_unix_ms?;
    let now = now_unix_ms();
    if deadline <= now {
        return Some(std::time::Duration::from_millis(1));
    }
    Some(std::time::Duration::from_millis(deadline - now))
}

fn now_unix_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
