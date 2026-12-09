//! Unified `AiGateway` executor — single invoke pipeline with fallback/ledgers.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use forge_module_ai_api::{
    error_codes, AiError, AiFuture, AiGateway, AiStreamFuture, AttemptSummary, CallContext,
    InvocationOutcome, MediaJobFuture, MediaJobHandle, ModelInvocation, ModelRequest,
    ModelResponse, ModelStream, OperationKind, RealtimeFuture, RealtimeInvocation,
    ResolvedInvocation, StreamEvent, Usage,
};
use futures_util::StreamExt;
use serde_json::Value;

use crate::adapter::{
    AdapterCall, AdapterCallMeta, AdapterOutcome, AdapterRegistry, AdapterStreamEvent,
    ProviderAdapter,
};
use crate::admission::{
    AdmissionContext, AdmissionController, AdmissionDecision, AdmissionLease, RateLimitScope,
};
use crate::billing::{estimate_cost, settle_cost};
use crate::budget::{BudgetLedger, BudgetLease, BudgetRequest};
use crate::credential::{CredentialContext, CredentialPool};
use crate::persistence::{
    AttemptRecord, InvocationFinish, InvocationSink, InvocationStart, MediaJobSink,
    PromptSnapshot,
};
use crate::prompt::{compile_prompt, PromptStore};
use crate::route::{RouteContext, RouteResolveError, RouteResolver};
use crate::snapshot::{ControlPlaneSnapshot, SharedControlPlane};

static INVOCATION_SEQ: AtomicU64 = AtomicU64::new(1);

pub struct ModelGatewayBuilder {
    control_plane: Option<SharedControlPlane>,
    adapters: Option<AdapterRegistry>,
    credentials: Option<Arc<CredentialPool>>,
    admission: Option<Arc<dyn AdmissionController>>,
    budget: Option<Arc<dyn BudgetLedger>>,
    prompts: Option<Arc<PromptStore>>,
    invocations: Option<Arc<dyn InvocationSink>>,
    media_jobs: Option<Arc<dyn MediaJobSink>>,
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

    pub fn prompts(mut self, prompts: Arc<PromptStore>) -> Self {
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

    pub fn build(self) -> Result<UnifiedModelGateway, AiError> {
        Ok(UnifiedModelGateway {
            control_plane: self.control_plane.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing control_plane")
            })?,
            adapters: Arc::new(self.adapters.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing adapters")
            })?),
            credentials: self.credentials.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing credentials")
            })?,
            admission: self.admission.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing admission")
            })?,
            budget: self.budget,
            prompts: self.prompts.unwrap_or_else(|| Arc::new(PromptStore::new())),
            invocations: self.invocations.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing invocations sink")
            })?,
            media_jobs: self.media_jobs.ok_or_else(|| {
                AiError::invalid_request("ModelGatewayBuilder missing media_jobs sink")
            })?,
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
    prompts: Arc<PromptStore>,
    invocations: Arc<dyn InvocationSink>,
    media_jobs: Arc<dyn MediaJobSink>,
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

        let prompt_snapshot = self.compile_prompt_snapshot(&resolved, &invocation.request)?;
        let invocation_id = format!(
            "inv_{}",
            INVOCATION_SEQ.fetch_add(1, Ordering::Relaxed)
        );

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

        let mut finish_guard = FinishGuard::new(Arc::clone(&self.invocations), invocation_id.clone());

        let estimated_tokens = estimate_tokens(&invocation.request);
        let mut tenant_budget = self.reserve_tenant_budget(
            &ctx,
            &resolved,
            estimated_tokens,
        )?;

        let first_connection = resolved
            .ordered_targets
            .first()
            .map(|t| t.deployment.connection_id.clone())
            .unwrap_or_default();

        let policy_id = resolved.admission.clone();
        let (mut connection_lease, mut connection_delayed) = self.acquire(
            &AdmissionContext {
                scope: RateLimitScope::Connection(first_connection),
                now_unix_ms: now_unix_ms(),
                estimated_tokens,
                tenant_id: ctx.tenant_id.clone(),
                budget_micros: None,
                reserve_micros: None,
                policy_id: policy_id.clone(),
            },
        )?;

        let mut attempts = Vec::new();
        let mut last_error: Option<AiError> = None;
        let request_tools = chat_tools(&invocation.request);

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
                        budget_micros: None,
                        reserve_micros: None,
                        policy_id: policy_id.clone(),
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
                let (mut cred_lease, cred_delayed) = match self.acquire(&AdmissionContext {
                    scope: RateLimitScope::Credential(cred_id.clone()),
                    now_unix_ms: now_unix_ms(),
                    estimated_tokens,
                    tenant_id: ctx.tenant_id.clone(),
                    budget_micros: None,
                    reserve_micros: None,
                    policy_id: policy_id.clone(),
                }) {
                    Ok(v) => v,
                    Err(err) => {
                        self.credentials
                            .record_failure(&cred_id, err.code());
                        last_error = Some(err);
                        break;
                    }
                };

                let (mut dep_lease, dep_delayed) = match self.acquire(&AdmissionContext {
                    scope: RateLimitScope::Deployment(target.deployment.id.clone()),
                    now_unix_ms: now_unix_ms(),
                    estimated_tokens,
                    tenant_id: ctx.tenant_id.clone(),
                    budget_micros: None,
                    reserve_micros: None,
                    policy_id: policy_id.clone(),
                }) {
                    Ok(v) => v,
                    Err(err) => {
                        self.credentials
                            .record_failure(&cred_id, err.code());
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
                    request: &invocation.request,
                    deadline: deadline_from_ctx(&ctx),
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
                        let cost = settle_cost(&target.deployment.billing, &outcome.usage)
                            .unwrap_or(0);
                        dep_lease.commit_budget(cost);
                        cred_lease.commit_budget(cost);
                        connection_lease.commit_budget(cost);
                        if let (Some(ledger), Some(lease)) =
                            (self.budget.as_ref(), tenant_budget.take())
                        {
                            ledger.commit(lease, cost);
                        }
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

                        finish_guard.complete(InvocationFinish {
                            invocation_id: invocation_id.clone(),
                            status: "completed".into(),
                            error_code: None,
                            cost_micros: cost,
                            finish_reason: outcome.finish_reason.clone(),
                        })?;

                        return Ok(InvocationOutcome::Completed(ModelResponse {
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
                        }));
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
                            finish_reason: None,
                        })?;
                        return Ok(InvocationOutcome::Accepted(state.handle));
                    }
                    Err(err) => {
                        let code = err.code();
                        let outcome_unknown = code == error_codes::AI_OUTCOME_UNKNOWN;
                        let retryable_rate = code == error_codes::AI_RATE_LIMITED;
                        let retryable_timeout = code == error_codes::AI_DEADLINE_EXCEEDED;
                        let auth_retry = code == error_codes::AI_PROVIDER_AUTH;
                        let non_retryable = code == error_codes::AI_INVALID_REQUEST
                            || code == error_codes::AI_SCHEMA_VALIDATION_FAILED;

                        if retryable_rate {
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
                        attempts.push(AttemptSummary {
                            deployment_id: target.deployment.id.clone(),
                            credential_id: Some(cred_id.clone()),
                            status: "error".into(),
                            error_code: Some(code.to_string()),
                            latency_ms,
                            fallback_reason: if retryable_rate {
                                Some("rate_limited".into())
                            } else {
                                None
                            },
                            rate_delayed_ms,
                        });

                        last_error = Some(err);
                        if non_retryable || outcome_unknown {
                            break 'targets;
                        }
                        if retryable_rate || auth_retry || retryable_timeout {
                            exclude_credentials.insert(cred_id);
                            drop(dep_lease);
                            drop(cred_lease);
                            continue;
                        }
                        break 'targets;
                    }
                }
            }
        }

        if let (Some(ledger), Some(lease)) = (self.budget.as_ref(), tenant_budget.take()) {
            ledger.release(lease);
        }

        let err = last_error.unwrap_or_else(|| {
            AiError::new(
                error_codes::AI_NO_ELIGIBLE_DEPLOYMENT,
                format!("no eligible deployment for route `{}`", invocation.route),
            )
        });
        finish_guard.complete(InvocationFinish {
            invocation_id,
            status: "failed".into(),
            error_code: Some(err.code().to_string()),
            cost_micros: 0,
            finish_reason: None,
        })?;
        Err(err)
    }

    fn reserve_tenant_budget(
        &self,
        ctx: &CallContext,
        resolved: &crate::route::ResolvedRoute,
        estimated_tokens: u64,
    ) -> Result<Option<BudgetLease>, AiError> {
        let (Some(ledger), Some(tenant)) = (self.budget.as_ref(), ctx.tenant_id.as_ref()) else {
            return Ok(None);
        };
        let Some(first) = resolved.ordered_targets.first() else {
            return Ok(None);
        };
        let usage = Usage {
            input_tokens: estimated_tokens,
            output_tokens: estimated_tokens / 2,
            ..Usage::default()
        };
        let reserve = estimate_cost(&first.deployment.billing, &usage).unwrap_or(1).max(1);
        // Ceiling comes from attached ledger policy at call sites; use a wide default here.
        let budget_micros = reserve.saturating_mul(1_000).max(reserve);
        Ok(Some(ledger.reserve(&BudgetRequest {
            tenant_id: tenant.clone(),
            budget_micros,
            reserve_micros: reserve,
        })?))
    }

    fn acquire(
        &self,
        ctx: &AdmissionContext,
    ) -> Result<(AdmissionLease, u64), AiError> {
        match self.admission.acquire(ctx) {
            AdmissionDecision::Allowed {
                lease,
                rate_delayed_ms,
            } => Ok((lease, rate_delayed_ms)),
            AdmissionDecision::Denied {
                code, message, ..
            } => Err(AiError::new(code, message)),
        }
    }

    fn compile_prompt_snapshot(
        &self,
        resolved: &crate::route::ResolvedRoute,
        request: &ModelRequest,
    ) -> Result<PromptSnapshot, AiError> {
        let Some(binding) = &resolved.prompt_binding else {
            return Ok(PromptSnapshot {
                key: None,
                version: None,
                content_hash: None,
            });
        };
        let _ = request;
        let empty: BTreeMap<String, Value> = BTreeMap::new();
        if let Ok(compiled) = compile_prompt(self.prompts.as_ref(), binding, &empty, None) {
            return Ok(PromptSnapshot {
                key: Some(compiled.key),
                version: Some(compiled.version),
                content_hash: Some(compiled.content_hash),
            });
        }
        Ok(PromptSnapshot {
            key: Some(binding.prompt_key.clone()),
            version: binding.version.clone(),
            content_hash: None,
        })
    }
}

impl AiGateway for UnifiedModelGateway {
    fn invoke<'a>(&'a self, ctx: CallContext, invocation: ModelInvocation) -> AiFuture<'a> {
        Box::pin(async move { self.invoke_inner(ctx, invocation).await })
    }

    fn stream<'a>(&'a self, ctx: CallContext, invocation: ModelInvocation) -> AiStreamFuture<'a> {
        Box::pin(async move {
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
            let target = resolved.ordered_targets.first().ok_or_else(|| {
                AiError::new(
                    error_codes::AI_NO_ELIGIBLE_DEPLOYMENT,
                    "no stream-capable deployment",
                )
            })?;
            if !target.deployment.capabilities.streaming {
                return Err(AiError::new(
                    error_codes::AI_CAPABILITY_UNSATISFIED,
                    "deployment does not support streaming",
                ));
            }
            let connection = snapshot
                .connections
                .get(&target.deployment.connection_id)
                .ok_or_else(|| AiError::invalid_request("unknown connection"))?;
            let selected = self
                .credentials
                .select(&CredentialContext::new(
                    target.deployment.connection_id.clone(),
                    now_unix_ms(),
                ))
                .await?;
            let adapter = self.adapters.get(&target.deployment.endpoint.adapter_id)?;
            let invocation_id = format!("inv_{}", INVOCATION_SEQ.fetch_add(1, Ordering::Relaxed));
            let call = AdapterCall {
                connection,
                deployment: &target.deployment,
                endpoint: &target.deployment.endpoint,
                credential: &selected.lease,
                request: &invocation.request,
                deadline: deadline_from_ctx(&ctx),
                meta: AdapterCallMeta {
                    invocation_id: Some(&invocation_id),
                    tenant_id: ctx.tenant_id.as_deref(),
                    route: Some(&invocation.route),
                    idempotency_key: ctx.idempotency_key.as_deref(),
                },
            };
            let adapter_stream = adapter.stream(call).await?;
            self.credentials
                .record_success(&selected.lease.credential_id);
            let route = invocation.route.clone();
            let deployment = target.deployment.clone();
            let control_plane_version = resolved.control_plane_version;
            let route_version = resolved.definition_version;
            let cred_id = selected.lease.credential_id.clone();

            Ok(map_adapter_stream(
                adapter_stream,
                route,
                deployment,
                cred_id,
                invocation_id,
                control_plane_version,
                route_version,
            ))
        })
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
            if ctx.tenant_id != handle.tenant_id {
                return Err(AiError::invalid_request(
                    "media job handle tenant/route mismatch",
                ));
            }
            self.media_jobs.get(&handle)
        })
    }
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

fn map_adapter_stream(
    adapter_stream: crate::adapter::AdapterEventStream,
    route: forge_module_ai_api::RouteKey,
    deployment: crate::snapshot::ModelDeployment,
    cred_id: String,
    invocation_id: String,
    control_plane_version: u64,
    route_version: u64,
) -> ModelStream {
    Box::pin(futures_util::stream::unfold(
        (adapter_stream, false),
        move |(mut stream, done)| {
            let route = route.clone();
            let deployment = deployment.clone();
            let cred_id = cred_id.clone();
            let invocation_id = invocation_id.clone();
            async move {
                if done {
                    return None;
                }
                match stream.next().await {
                    None => None,
                    Some(Ok(AdapterStreamEvent::TextDelta { text })) => {
                        Some((Ok(StreamEvent::TextDelta { text }), (stream, false)))
                    }
                    Some(Ok(AdapterStreamEvent::ToolCallDelta {
                        call_id,
                        name,
                        arguments_delta,
                    })) => Some((
                        Ok(StreamEvent::ToolCallDelta {
                            call_id,
                            name,
                            arguments_delta,
                        }),
                        (stream, false),
                    )),
                    Some(Ok(AdapterStreamEvent::Error { code, message })) => {
                        Some((Ok(StreamEvent::Error { code, message }), (stream, false)))
                    }
                    Some(Ok(AdapterStreamEvent::Completed {
                        output,
                        usage,
                        finish_reason,
                        ..
                    })) => Some((
                        Ok(StreamEvent::Completed {
                            response: ModelResponse {
                                invocation_id,
                                route,
                                operation: OperationKind::Chat,
                                output,
                                resolved: ResolvedInvocation {
                                    deployment_id: deployment.id.clone(),
                                    provider_connection_id: deployment.connection_id.clone(),
                                    credential_id: Some(cred_id),
                                    upstream_model: deployment.upstream_model.clone(),
                                    protocol: deployment.endpoint.adapter_id.clone(),
                                    prompt_key: None,
                                    prompt_version: None,
                                    prompt_hash: None,
                                    route_version,
                                    control_plane_version,
                                },
                                usage,
                                attempts: Vec::new(),
                                finish_reason,
                            },
                        }),
                        (stream, true),
                    )),
                    Some(Err(err)) => Some((Err(err), (stream, true))),
                }
            }
        },
    ))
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
