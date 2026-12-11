//! Async multi-turn agent driver (lease-owned effect dispatch).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use forge_contracts::agent::{
    AgentContractError, AgentContractResult, AgentEffect, AgentRunClaim, AgentRunState,
    AgentRunStatus, AgentRunStore, AgentStreamEvent, EffectStatus, FencingToken, ModelAttempt,
    ModelAttemptStatus, ModelAttemptStore, ModelRequest, ModelTurnEvent, PendingEffect,
    ToolCallKey,
};
use forge_kernel::core::Cancellation;
use futures_util::StreamExt;
use uuid::Uuid;

use crate::approval::{ApprovalExecutor, DrainOutcome};
use crate::effect::{pending_effects_for, tool_idempotency_key};
use crate::event_sink::AgentEventSink;
use crate::model::StreamingModelGateway;
use crate::tool::{AgentPrincipal, ToolRegistry};
use crate::transition::{reduce, AgentTransition, TransitionResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverOutcome {
    WaitingForApproval { tool_call_keys: Vec<ToolCallKey> },
    WaitingForInput,
    Finished,
    OutcomeUnknown { code: String },
    Failed { code: String, message: String },
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct DriverLimits {
    pub max_model_turns: u32,
    pub max_tool_calls: u32,
    pub run_timeout: Option<Duration>,
    pub tool_timeout: Duration,
    pub approval_ttl: Duration,
    pub max_tool_result_bytes: usize,
}

impl Default for DriverLimits {
    fn default() -> Self {
        Self {
            max_model_turns: 16,
            max_tool_calls: 32,
            run_timeout: None,
            tool_timeout: Duration::from_secs(30),
            approval_ttl: Duration::from_secs(15 * 60),
            max_tool_result_bytes: 64 * 1024,
        }
    }
}

pub trait RunControl: Send + Sync {
    fn wait_cancelled<'a>(
        &'a self,
        run_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>>;

    /// One-shot durable cancel check (used between steps and while paused).
    fn cancelled_now<'a>(
        &'a self,
        _run_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<bool>> + Send + 'a>> {
        Box::pin(async { Ok(false) })
    }
}

/// Lease-owned effect outbox. The same `drive()` loop that commits a
/// `TransitionResult` claims and finishes these rows (design §10.8).
pub trait EffectOutbox: Send + Sync {
    fn claim_next_effect<'a>(
        &'a self,
        run_id: &'a str,
        fencing: FencingToken,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<Option<PendingEffect>>> + Send + 'a>>;

    fn finish_effect<'a>(
        &'a self,
        run_id: &'a str,
        fencing: FencingToken,
        effect_id: &'a str,
        status: EffectStatus,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>>;
}

/// Never cancels — used by tests that drive cancellation via [`Cancellation`].
pub struct NeverCancel;

impl RunControl for NeverCancel {
    fn wait_cancelled<'a>(
        &'a self,
        _run_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>> {
        Box::pin(async {
            std::future::pending::<()>().await;
            Ok(())
        })
    }
}

#[derive(Clone, Default)]
pub struct MemoryModelAttemptStore {
    attempts: Arc<Mutex<Vec<ModelAttempt>>>,
}

impl MemoryModelAttemptStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn attempts(&self) -> Vec<ModelAttempt> {
        self.attempts.lock().expect("poison").clone()
    }
}

impl ModelAttemptStore for MemoryModelAttemptStore {
    fn begin_attempt<'a>(
        &'a self,
        attempt: ModelAttempt,
    ) -> forge_contracts::agent::VersionedStoreFuture<'a, ()> {
        Box::pin(async move {
            self.attempts
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?
                .push(attempt);
            Ok(())
        })
    }

    fn finish_attempt<'a>(
        &'a self,
        run_id: &'a str,
        attempt_id: &'a str,
        status: ModelAttemptStatus,
        finished_at_unix: u64,
    ) -> forge_contracts::agent::VersionedStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut guard = self
                .attempts
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            if let Some(a) = guard
                .iter_mut()
                .rev()
                .find(|a| a.run_id == run_id && a.attempt_id == attempt_id)
            {
                a.status = status;
                a.finished_at_unix = Some(finished_at_unix);
            }
            Ok(())
        })
    }

    fn mark_interrupted<'a>(
        &'a self,
        run_id: &'a str,
    ) -> forge_contracts::agent::VersionedStoreFuture<'a, Vec<String>> {
        Box::pin(async move {
            let mut guard = self
                .attempts
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            let mut ids = Vec::new();
            let now = now_unix();
            for a in guard
                .iter_mut()
                .filter(|a| a.run_id == run_id && a.status == ModelAttemptStatus::InFlight)
            {
                a.status = ModelAttemptStatus::Interrupted;
                a.finished_at_unix = Some(now);
                ids.push(a.attempt_id.clone());
            }
            Ok(ids)
        })
    }
}

pub struct AgentDriver {
    pub model: Arc<dyn StreamingModelGateway>,
    pub tools: ToolRegistry,
    pub approvals: ApprovalExecutor,
    pub attempts: Arc<dyn ModelAttemptStore>,
    pub limits: DriverLimits,
    pub principal: AgentPrincipal,
}

impl AgentDriver {
    pub fn new(
        model: Arc<dyn StreamingModelGateway>,
        tools: ToolRegistry,
        attempts: Arc<dyn ModelAttemptStore>,
        principal: AgentPrincipal,
    ) -> Self {
        let approvals = ApprovalExecutor::new();
        Self {
            model,
            tools,
            approvals,
            attempts,
            limits: DriverLimits::default(),
            principal,
        }
    }

    pub async fn drive<S: AgentRunStore + EffectOutbox>(
        &self,
        store: &S,
        run_id: &str,
        fencing: FencingToken,
        cancel: &Cancellation,
        control: &dyn RunControl,
        events: &dyn AgentEventSink,
    ) -> AgentContractResult<DriverOutcome> {
        let mut model_turns = 0u32;
        let mut tool_calls = 0u32;

        loop {
            if cancel.is_cancelled() {
                return self
                    .apply_and_save(
                        store,
                        run_id,
                        fencing,
                        AgentTransition::Cancel {
                            reason: "cancelled".into(),
                        },
                        events,
                    )
                    .await
                    .map(|_| DriverOutcome::Cancelled);
            }
            if control.cancelled_now(run_id).await? {
                return self
                    .apply_and_save(
                        store,
                        run_id,
                        fencing,
                        AgentTransition::Cancel {
                            reason: "run_control_cancelled".into(),
                        },
                        events,
                    )
                    .await
                    .map(|_| DriverOutcome::Cancelled);
            }

            let (claim, mut state) = store
                .load_versioned(run_id)
                .await?
                .ok_or_else(|| AgentContractError::RunNotFound(run_id.to_string()))?;

            // Consume this run's outbox first: the lease owner that committed a
            // transition also claims and executes its pending effects.
            if let Some(effect) = store.claim_next_effect(run_id, fencing).await? {
                let dispatched = match &effect.effect {
                    AgentEffect::CallModel(request) => {
                        if state.status == AgentRunStatus::AwaitingModel
                            && state.pending_model_call.as_ref() == Some(request)
                            && model_turns < self.limits.max_model_turns
                        {
                            model_turns = model_turns.saturating_add(1);
                            let outcome = self
                                .run_model_turn(
                                    store, &claim, &state, fencing, request, cancel, control,
                                    events,
                                )
                                .await?;
                            store
                                .finish_effect(
                                    run_id,
                                    fencing,
                                    &effect.effect_id,
                                    EffectStatus::Succeeded,
                                )
                                .await?;
                            if let Some(out) = outcome {
                                return Ok(out);
                            }
                            true
                        } else {
                            false
                        }
                    }
                    AgentEffect::ExecuteTool { tool_call_key } => {
                        let executable = matches!(
                            state.status,
                            AgentRunStatus::AwaitingTools | AgentRunStatus::Running
                        ) && matches!(
                            ApprovalExecutor::next_executable(&state)?,
                            DrainOutcome::Executed {
                                tool_call_key: ref executed
                            } if executed == tool_call_key
                        ) && tool_calls < self.limits.max_tool_calls;
                        if executable {
                            tool_calls = tool_calls.saturating_add(1);
                            let outcome = self
                                .run_tool_effect(
                                    store,
                                    &claim,
                                    &mut state,
                                    fencing,
                                    tool_call_key.clone(),
                                    cancel,
                                    control,
                                    events,
                                )
                                .await?;
                            store
                                .finish_effect(
                                    run_id,
                                    fencing,
                                    &effect.effect_id,
                                    EffectStatus::Succeeded,
                                )
                                .await?;
                            if let Some(out) = outcome {
                                return Ok(out);
                            }
                            true
                        } else {
                            false
                        }
                    }
                };
                if !dispatched {
                    // Stale effect for a state that already advanced (or a
                    // limit reached); mark dispatched so recovery does not
                    // replay it.
                    store
                        .finish_effect(run_id, fencing, &effect.effect_id, EffectStatus::Succeeded)
                        .await?;
                }
                continue;
            }

            match state.status {
                AgentRunStatus::Done => return Ok(DriverOutcome::Finished),
                AgentRunStatus::Cancelled => return Ok(DriverOutcome::Cancelled),
                AgentRunStatus::Failed => {
                    return Ok(DriverOutcome::Failed {
                        code: "RUN_FAILED".into(),
                        message: state.failure_message.unwrap_or_else(|| "failed".into()),
                    });
                }
                AgentRunStatus::OutcomeUnknown => {
                    return Ok(DriverOutcome::OutcomeUnknown {
                        code: "OUTCOME_UNKNOWN".into(),
                    });
                }
                AgentRunStatus::AwaitingApproval => {
                    let keys = state
                        .pending_approval_calls()
                        .into_iter()
                        .map(|c| c.tool_call_key)
                        .collect();
                    return Ok(DriverOutcome::WaitingForApproval {
                        tool_call_keys: keys,
                    });
                }
                AgentRunStatus::AwaitingModel => {
                    if model_turns >= self.limits.max_model_turns {
                        self.apply_and_save(
                            store,
                            run_id,
                            fencing,
                            AgentTransition::Cancel {
                                reason: "max_model_turns".into(),
                            },
                            events,
                        )
                        .await?;
                        return Ok(DriverOutcome::Failed {
                            code: "MAX_MODEL_TURNS".into(),
                            message: "max model turns exceeded".into(),
                        });
                    }
                    model_turns = model_turns.saturating_add(1);
                    let request = state.pending_model_call.clone().ok_or_else(|| {
                        AgentContractError::InvalidTransition("missing pending model call".into())
                    })?;
                    let outcome = self
                        .run_model_turn(
                            store, &claim, &state, fencing, &request, cancel, control, events,
                        )
                        .await?;
                    if let Some(out) = outcome {
                        return Ok(out);
                    }
                }
                AgentRunStatus::AwaitingTools | AgentRunStatus::Running => {
                    if tool_calls >= self.limits.max_tool_calls {
                        return Ok(DriverOutcome::Failed {
                            code: "MAX_TOOL_CALLS".into(),
                            message: "max tool calls exceeded".into(),
                        });
                    }
                    match ApprovalExecutor::next_executable(&state)? {
                        DrainOutcome::PausedForApproval { tool_call_keys } => {
                            return Ok(DriverOutcome::WaitingForApproval { tool_call_keys });
                        }
                        DrainOutcome::BatchComplete => {
                            // Should have queued model; reload.
                            continue;
                        }
                        DrainOutcome::StoppedUnknown {
                            tool_call_key,
                            code,
                        } => {
                            self.apply_and_save(
                                store,
                                run_id,
                                fencing,
                                AgentTransition::ToolUnknown {
                                    tool_call_key,
                                    code: code.clone(),
                                },
                                events,
                            )
                            .await?;
                            return Ok(DriverOutcome::OutcomeUnknown { code });
                        }
                        DrainOutcome::Executed { tool_call_key } => {
                            tool_calls = tool_calls.saturating_add(1);
                            let outcome = self
                                .run_tool_effect(
                                    store,
                                    &claim,
                                    &mut state,
                                    fencing,
                                    tool_call_key,
                                    cancel,
                                    control,
                                    events,
                                )
                                .await?;
                            if let Some(out) = outcome {
                                return Ok(out);
                            }
                        }
                    }
                }
            }
        }
    }

    async fn run_model_turn<S: AgentRunStore>(
        &self,
        store: &S,
        claim: &AgentRunClaim,
        state: &AgentRunState,
        fencing: FencingToken,
        request: &ModelRequest,
        cancel: &Cancellation,
        control: &dyn RunControl,
        events: &dyn AgentEventSink,
    ) -> AgentContractResult<Option<DriverOutcome>> {
        let attempt_id = Uuid::new_v4().to_string();
        self.attempts
            .begin_attempt(ModelAttempt {
                run_id: state.run_id.clone(),
                turn: request.turn,
                attempt_id: attempt_id.clone(),
                status: ModelAttemptStatus::InFlight,
                started_at_unix: now_unix(),
                finished_at_unix: None,
            })
            .await?;
        events
            .emit(AgentStreamEvent::MessageStarted {
                attempt_id: attempt_id.clone(),
            })
            .await?;

        let mut model_stream = self.model.stream_complete(request);
        // Pin<Box<...>> so a transient Err can re-arm without tokio::pin!.
        let mut cancel_fut = control.wait_cancelled(&state.run_id);
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    let _ = self.attempts.finish_attempt(
                        &state.run_id,
                        &attempt_id,
                        ModelAttemptStatus::Interrupted,
                        now_unix(),
                    ).await;
                    self.apply_and_save(
                        store,
                        &state.run_id,
                        fencing,
                        AgentTransition::ModelInterrupted {
                            attempt_id,
                            reason: "cancelled".into(),
                        },
                        events,
                    ).await?;
                    return Ok(Some(DriverOutcome::Cancelled));
                }
                res = &mut cancel_fut => match res {
                    Ok(()) => {
                        let _ = self.attempts.finish_attempt(
                            &state.run_id,
                            &attempt_id,
                            ModelAttemptStatus::Interrupted,
                            now_unix(),
                        ).await;
                        self.apply_and_save(
                            store,
                            &state.run_id,
                            fencing,
                            AgentTransition::ModelInterrupted {
                                attempt_id,
                                reason: "run_control_cancelled".into(),
                            },
                            events,
                        ).await?;
                        return Ok(Some(DriverOutcome::Cancelled));
                    }
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "cancel watchdog transient error; re-arming"
                        );
                        cancel_fut = control.wait_cancelled(&state.run_id);
                    }
                },
                next = model_stream.next() => {
                    match next {
                        None => {
                            self.attempts.finish_attempt(
                                &state.run_id,
                                &attempt_id,
                                ModelAttemptStatus::Failed,
                                now_unix(),
                            ).await?;
                            return Ok(Some(DriverOutcome::Failed {
                                code: "MODEL_FAILED".into(),
                                message: "model stream ended without Completed".into(),
                            }));
                        }
                        Some(Ok(ModelTurnEvent::TextDelta { text })) => {
                            events
                                .emit(AgentStreamEvent::TextDelta {
                                    attempt_id: attempt_id.clone(),
                                    text,
                                })
                                .await?;
                        }
                        Some(Ok(ModelTurnEvent::Completed(response))) => {
                            self.attempts.finish_attempt(
                                &state.run_id,
                                &attempt_id,
                                ModelAttemptStatus::Completed,
                                now_unix(),
                            ).await?;
                            events
                                .emit(AgentStreamEvent::MessageCompleted {
                                    attempt_id: attempt_id.clone(),
                                })
                                .await?;
                            self.commit_transition(
                                store,
                                claim,
                                state,
                                fencing,
                                AgentTransition::ModelCompleted(response),
                                events,
                            ).await?;
                            return Ok(None);
                        }
                        Some(Err(err)) => {
                            self.attempts.finish_attempt(
                                &state.run_id,
                                &attempt_id,
                                ModelAttemptStatus::Failed,
                                now_unix(),
                            ).await?;
                            return Ok(Some(DriverOutcome::Failed {
                                code: "MODEL_FAILED".into(),
                                message: err.to_string(),
                            }));
                        }
                    }
                }
            }
        }
    }

    async fn run_tool_effect<S: AgentRunStore>(
        &self,
        store: &S,
        claim: &AgentRunClaim,
        state: &mut AgentRunState,
        fencing: FencingToken,
        tool_call_key: ToolCallKey,
        cancel: &Cancellation,
        _control: &dyn RunControl,
        events: &dyn AgentEventSink,
    ) -> AgentContractResult<Option<DriverOutcome>> {
        let call = state
            .pending_tool_calls
            .iter()
            .find(|c| c.tool_call_key == tool_call_key)
            .cloned()
            .ok_or_else(|| {
                AgentContractError::InvalidTransition(format!(
                    "missing pending tool {}",
                    tool_call_key
                ))
            })?;

        // Denied approvals become a tool result without handler I/O.
        if matches!(
            state.approval_state.decision(tool_call_key.as_str()),
            Some(forge_contracts::agent::ApprovalDecision::Denied)
        ) {
            let reason = state
                .approval_state
                .entry(tool_call_key.as_str())
                .and_then(|e| e.reason.clone())
                .unwrap_or_else(|| "denied".into());
            self.commit_transition(
                store,
                claim,
                state,
                fencing,
                AgentTransition::ToolFailed {
                    tool_call_key,
                    code: "DENIED".into(),
                    message: reason,
                },
                events,
            )
            .await?;
            return Ok(None);
        }

        state
            .tool_execution_ledger
            .mark_inflight(tool_call_key.as_str())?;
        store
            // ToolCallStarted is emitted by the reducer when the run enters
            // AwaitingTools; do not emit a second event here.
            .save_fenced(state, claim.version, fencing, Vec::new(), Vec::new())
            .await?;
        let (claim, state) = store
            .load_versioned(&state.run_id)
            .await?
            .ok_or_else(|| AgentContractError::RunNotFound(state.run_id.clone()))?;

        let idem = tool_idempotency_key(&state.run_id, &tool_call_key);
        let invoke = self.tools.invoke_keyed(
            &self.principal,
            cancel,
            &call.name,
            call.arguments.clone(),
            tool_call_key.as_str(),
            &idem,
        );

        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                self.commit_transition(
                    store,
                    &claim,
                    &state,
                    fencing,
                    AgentTransition::ToolUnknown {
                        tool_call_key,
                        code: "CANCELLED_IN_FLIGHT".into(),
                    },
                    events,
                ).await?;
                Ok(Some(DriverOutcome::OutcomeUnknown {
                    code: "CANCELLED_IN_FLIGHT".into(),
                }))
            }
            result = invoke => {
                match result {
                    Ok((_, output)) => {
                        let capped = cap_result(output, self.limits.max_tool_result_bytes);
                        self.commit_transition(
                            store,
                            &claim,
                            &state,
                            fencing,
                            AgentTransition::ToolSucceeded {
                                tool_call_key,
                                output: capped,
                            },
                            events,
                        ).await?;
                        Ok(None)
                    }
                    Err(crate::error::AgentError::Cancelled) => {
                        self.commit_transition(
                            store,
                            &claim,
                            &state,
                            fencing,
                            AgentTransition::ToolUnknown {
                                tool_call_key,
                                code: "CANCELLED_IN_FLIGHT".into(),
                            },
                            events,
                        ).await?;
                        Ok(Some(DriverOutcome::OutcomeUnknown {
                            code: "CANCELLED_IN_FLIGHT".into(),
                        }))
                    }
                    Err(crate::error::AgentError::AuditFailed(message)) => {
                        self.commit_transition(
                            store,
                            &claim,
                            &state,
                            fencing,
                            AgentTransition::ToolUnknown {
                                tool_call_key,
                                code: "AUDIT_FAILED".into(),
                            },
                            events,
                        ).await?;
                        Ok(Some(DriverOutcome::OutcomeUnknown {
                            code: format!("AUDIT_FAILED: {message}"),
                        }))
                    }
                    Err(err) => {
                        self.commit_transition(
                            store,
                            &claim,
                            &state,
                            fencing,
                            AgentTransition::ToolFailed {
                                tool_call_key,
                                code: "TOOL_FAILED".into(),
                                message: err.to_string(),
                            },
                            events,
                        ).await?;
                        Ok(None)
                    }
                }
            }
        }
    }

    async fn apply_and_save<S: AgentRunStore>(
        &self,
        store: &S,
        run_id: &str,
        fencing: FencingToken,
        transition: AgentTransition,
        events: &dyn AgentEventSink,
    ) -> AgentContractResult<AgentRunClaim> {
        let (claim, state) = store
            .load_versioned(run_id)
            .await?
            .ok_or_else(|| AgentContractError::RunNotFound(run_id.to_string()))?;
        self.commit_transition(store, &claim, &state, fencing, transition, events)
            .await
    }

    async fn commit_transition<S: AgentRunStore>(
        &self,
        store: &S,
        claim: &AgentRunClaim,
        state: &AgentRunState,
        fencing: FencingToken,
        transition: AgentTransition,
        events: &dyn AgentEventSink,
    ) -> AgentContractResult<AgentRunClaim> {
        let TransitionResult {
            mut next_state,
            effects,
            events: transition_events,
        } = reduce(state, transition)
            .map_err(|e| AgentContractError::InvalidTransition(e.to_string()))?;

        // Only dispatch effects returned by the reducer.
        let pending =
            pending_effects_for(&next_state.run_id, claim.version.saturating_add(1), effects);
        next_state.store_version = claim.version.saturating_add(1);

        // State, transition events and pending effects commit atomically in
        // the store; the sink handles only non-state-changing deltas.
        let _ = events;
        let new_claim = store
            .save_fenced(
                &next_state,
                claim.version,
                fencing,
                transition_events,
                pending,
            )
            .await?;
        // Lease owner: next drive loop iteration claims the committed effects.
        Ok(new_claim)
    }
}

fn cap_result(value: serde_json::Value, max_bytes: usize) -> serde_json::Value {
    let raw = value.to_string();
    if raw.len() <= max_bytes {
        return value;
    }
    let truncated: String = raw.chars().take(max_bytes.saturating_sub(32)).collect();
    serde_json::json!({
        "truncated": true,
        "marker": "[TOOL_RESULT_TRUNCATED]",
        "preview": truncated,
    })
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
