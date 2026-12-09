//! Durable turn orchestration over AgentDriver + AssistantAgentStore (Task 9).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use forge_agent::{
    reduce, AgentDriver, AgentPrincipal, AgentRunState, AgentRunStatus, AgentRunStore,
    AgentTransition, DriverLimits, DriverOutcome, FencingToken, MemoryModelAttemptStore,
    PendingEffect, RunControl, StreamingModelGateway, ToolCallKey, ToolRegistry,
};
use forge_contracts::agent::{
    AgentContractError, AgentContractResult, AgentMessage, AgentRole, AgentRunClaim,
    AgentStreamEvent, ApprovalDecision, ApprovalEntry, ModelAttemptStore, VersionedStoreFuture,
};
use forge_kernel::core::Cancellation;
use uuid::Uuid;

use crate::agent_store::{
    AssistantAgentStore, AssistantRunEvent, AssistantRunEventKind, AssistantStoreError,
    AssistantThread, RunLease,
};
use crate::audit::{AssistantAuditSink, AssistantPageContext};
use crate::authority::{
    assert_resume_authority, assert_tool_still_authorized, AssistantRunMetadata,
};
use crate::events::StoreEventSink;
use crate::profile::Audience;
use crate::sources::{AUDIENCE_ATTR, PERMISSIONS_ATTR};
use crate::tool_source::AssistantAuthority;

/// Permission required to decide an `IndependentReview` (destructive) call.
pub const PERMISSION_APPROVAL_REVIEW: &str = "assistant.approval.review";

#[derive(Debug, thiserror::Error)]
pub enum AssistantTurnError {
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("store: {0}")]
    Store(String),
    #[error("driver: {0}")]
    Driver(String),
    #[error("audit: {0}")]
    Audit(String),
}

impl From<AssistantStoreError> for AssistantTurnError {
    fn from(value: AssistantStoreError) -> Self {
        match value {
            AssistantStoreError::NotFound => Self::NotFound,
            AssistantStoreError::Forbidden => Self::Forbidden,
            AssistantStoreError::VersionConflict { expected, actual } => {
                Self::Conflict(format!("expected {expected}, found {actual}"))
            }
            AssistantStoreError::Storage(s) => Self::Store(s),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnAccept {
    pub conversation_id: String,
    pub run_id: String,
    pub status: AgentRunStatus,
}

#[derive(Clone)]
pub struct AssistantTurnService {
    pub model: Arc<dyn StreamingModelGateway>,
    pub tools: ToolRegistry,
    pub store: Arc<dyn AssistantAgentStore>,
    pub audit: Arc<dyn AssistantAuditSink>,
    pub limits: DriverLimits,
    pub attempts: Arc<MemoryModelAttemptStore>,
}

impl AssistantTurnService {
    pub fn new(
        model: Arc<dyn StreamingModelGateway>,
        tools: ToolRegistry,
        store: Arc<dyn AssistantAgentStore>,
        audit: Arc<dyn AssistantAuditSink>,
    ) -> Self {
        Self {
            model,
            tools,
            store,
            audit,
            limits: DriverLimits::default(),
            attempts: Arc::new(MemoryModelAttemptStore::new()),
        }
    }

    /// Persist the turn accept (thread claim + RunStarted) without driving.
    /// HTTP hosts return this then resume under a lease; tests use [`Self::start_turn`].
    pub async fn accept_turn(
        &self,
        authority: AssistantAuthority,
        conversation_id: String,
        message: String,
        context: Option<AssistantPageContext>,
    ) -> Result<TurnAccept, AssistantTurnError> {
        if let Some(ctx) = &context {
            ctx.validate().map_err(AssistantTurnError::Invalid)?;
        }
        let scope_key = authority.tenant.scope_key();
        let mut thread = self
            .store
            .load_thread(
                &authority.actor_user_id,
                &scope_key,
                authority.audience,
                &conversation_id,
            )
            .await?
            .unwrap_or_else(|| AssistantThread {
                conversation_id: conversation_id.clone(),
                actor_user_id: authority.actor_user_id.clone(),
                tenant: authority.tenant.clone(),
                scope_key: scope_key.clone(),
                audience: authority.audience,
                summary: String::new(),
                active_run_id: None,
                version: 0,
            });
        if thread.version == 0 {
            thread.version = 1;
            thread = self.store.upsert_thread(thread).await?;
        }
        if let Some(active) = thread.active_run_id.as_deref() {
            let status = self
                .store
                .load_run_state(&authority.actor_user_id, &scope_key, active)
                .await?
                .map(|(_, state)| state.status);
            return Err(AssistantTurnError::Conflict(match status {
                Some(AgentRunStatus::AwaitingApproval) => {
                    "run waiting approval; decide or cancel it first".into()
                }
                _ => "conversation already has an active run".into(),
            }));
        }

        let run_id = Uuid::new_v4().to_string();
        // Empty allowlist means no tools (least privilege).
        let schemas: Vec<_> = self
            .tools
            .schemas()
            .into_iter()
            .filter(|schema| {
                authority
                    .allowed_tools
                    .iter()
                    .any(|allowed| allowed == &schema.name)
            })
            .collect();
        let mut state = AgentRunState::new(
            run_id.clone(),
            conversation_id.clone(),
            message.clone(),
            schemas,
        );
        if let Some(ctx) = &context {
            state.messages.insert(
                0,
                AgentMessage {
                    // Page context is untrusted user-context data, never a system instruction.
                    role: AgentRole::User,
                    content: ctx.quoted_for_model(),
                    name: None,
                    tool_call_id: None,
                    tool_calls: vec![],
                },
            );
        }
        let meta = AssistantRunMetadata::from_authority(&authority, &conversation_id);
        meta.store_into(&mut state)
            .map_err(AssistantTurnError::Invalid)?;

        let expected = thread.version;
        self.store
            .claim_active_run(&mut thread, &run_id, expected)
            .await?;
        self.store
            .save_run_state(
                &scope_key,
                &authority.actor_user_id,
                &authority.tenant,
                &state,
                None,
            )
            .await?;
        self.store
            .save_event(
                AssistantRunEvent {
                    run_id: run_id.clone(),
                    tenant: authority.tenant.clone(),
                    scope_key: scope_key.clone(),
                    actor_user_id: authority.actor_user_id.clone(),
                    conversation_id: conversation_id.clone(),
                    seq: 1,
                    kind: AssistantRunEventKind::RunStarted,
                    at_unix: now_unix(),
                },
                1,
            )
            .await?;

        Ok(TurnAccept {
            conversation_id,
            run_id,
            status: AgentRunStatus::AwaitingModel,
        })
    }

    /// Accept then drive to a terminal/pause status (deterministic tests).
    pub async fn start_turn(
        &self,
        authority: AssistantAuthority,
        conversation_id: String,
        message: String,
        context: Option<AssistantPageContext>,
    ) -> Result<TurnAccept, AssistantTurnError> {
        let accept = self
            .accept_turn(authority, conversation_id, message, context)
            .await?;
        let owner_id = format!("turn:{}", Uuid::new_v4());
        let outcome = self.resume_run(&accept.run_id, &owner_id).await?;
        let status = match outcome {
            DriverOutcome::Finished => AgentRunStatus::Done,
            DriverOutcome::WaitingForApproval { .. } => AgentRunStatus::AwaitingApproval,
            DriverOutcome::Cancelled => AgentRunStatus::Cancelled,
            DriverOutcome::Failed { .. } => AgentRunStatus::Failed,
            DriverOutcome::OutcomeUnknown { .. } => AgentRunStatus::OutcomeUnknown,
            DriverOutcome::WaitingForInput => AgentRunStatus::AwaitingTools,
        };
        Ok(TurnAccept {
            conversation_id: accept.conversation_id,
            run_id: accept.run_id,
            status,
        })
    }

    pub async fn submit_approval(
        &self,
        authority: AssistantAuthority,
        run_id: &str,
        tool_call_key: ToolCallKey,
        decision: ApprovalDecision,
        reason: Option<String>,
    ) -> Result<(), AssistantTurnError> {
        let scope_key = authority.tenant.scope_key();
        let profile = crate::profile::AssistantProfile {
            id: authority.profile_id.clone(),
            audience: authority.audience,
            instructions: String::new(),
            locale: "en".into(),
            timezone: "UTC".into(),
            sources: vec![],
            skills: vec![],
            tools: authority.allowed_tools.clone(),
            escalation: crate::profile::EscalationPolicy {
                max_turns: 10,
                handoff_queue: "ops".into(),
            },
        };

        let direct = match self
            .store
            .load_run_state(&authority.actor_user_id, &scope_key, run_id)
            .await
        {
            Ok(v) => v,
            // Existing run owned by another actor: reviewer path below decides.
            Err(AssistantStoreError::Forbidden) => None,
            Err(e) => return Err(e.into()),
        };
        let (owner_user_id, version, state) = match direct {
            Some((version, state)) => {
                let meta =
                    AssistantRunMetadata::load_from(&state).map_err(AssistantTurnError::Invalid)?;
                assert_resume_authority(&meta, &authority, &profile)
                    .map_err(|_| AssistantTurnError::Forbidden)?;
                (authority.actor_user_id.clone(), version, state)
            }
            None => {
                // Independent reviewer: resolve the run without actor scoping, then
                // re-verify tenant/profile/audience and the review permission.
                if !forge_kernel::core::permissions_grant(
                    authority.permissions.iter().map(String::as_str),
                    PERMISSION_APPROVAL_REVIEW,
                ) {
                    return Err(AssistantTurnError::Forbidden);
                }
                let Some((version, state, run_scope, run_actor, run_tenant)) =
                    self.store.resolve_run(run_id).await?
                else {
                    return Err(AssistantTurnError::NotFound);
                };
                if run_scope != scope_key || run_tenant != authority.tenant {
                    return Err(AssistantTurnError::Forbidden);
                }
                let meta =
                    AssistantRunMetadata::load_from(&state).map_err(AssistantTurnError::Invalid)?;
                if meta.profile_id != authority.profile_id
                    || meta.audience != authority.audience
                {
                    return Err(AssistantTurnError::Forbidden);
                }
                (run_actor, version, state)
            }
        };

        let call = state
            .pending_tool_calls
            .iter()
            .find(|c| c.tool_call_key == tool_call_key)
            .cloned()
            .ok_or(AssistantTurnError::NotFound)?;
        let live = self
            .tools
            .get(&call.name)
            .ok_or(AssistantTurnError::NotFound)?;
        assert_tool_still_authorized(
            &authority,
            &call.name,
            &live.def.permission,
            &call.origin,
            &live.def.schema.fingerprint.origin,
        )
        .map_err(|_| AssistantTurnError::Forbidden)?;

        let is_owner = authority.actor_user_id == owner_user_id;
        if call.approval == forge_contracts::agent::AgentApprovalPolicy::IndependentReview {
            let can_review = forge_kernel::core::permissions_grant(
                authority.permissions.iter().map(String::as_str),
                PERMISSION_APPROVAL_REVIEW,
            );
            if is_owner || !can_review {
                return Err(AssistantTurnError::Forbidden);
            }
        } else if !is_owner {
            return Err(AssistantTurnError::Forbidden);
        }

        {
            let entry = state
                .approval_state
                .entries
                .get(tool_call_key.as_str())
                .ok_or(AssistantTurnError::NotFound)?;
            if entry.decision != ApprovalDecision::Pending {
                return Err(AssistantTurnError::Conflict("already decided".into()));
            }
            if entry.expires_at_unix <= now_unix() {
                return Err(AssistantTurnError::Conflict("approval expired".into()));
            }
        }

        // Apply the decision through the pure reducer so status, ledger and
        // events (approval_decided + tool_call_started/denial result) stay
        // consistent with driver transitions.
        let transition = match decision {
            ApprovalDecision::Approved => AgentTransition::Approve {
                tool_call_key: tool_call_key.clone(),
                reviewer_id: authority.actor_user_id.clone(),
            },
            ApprovalDecision::Denied => AgentTransition::Reject {
                tool_call_key: tool_call_key.clone(),
                reviewer_id: authority.actor_user_id.clone(),
                reason: reason.clone().unwrap_or_default(),
            },
            ApprovalDecision::Pending => {
                return Err(AssistantTurnError::Conflict(
                    "approval must be approved or denied".into(),
                ))
            }
        };
        let result =
            reduce(&state, transition).map_err(|e| AssistantTurnError::Conflict(e.to_string()))?;

        let kinds = result
            .events
            .into_iter()
            .map(crate::events::project_event)
            .collect();
        let effects = forge_agent::pending_effects_for(
            run_id,
            version.saturating_add(1),
            result.effects,
        );
        self.store
            .commit_transition_state(
                &scope_key,
                &owner_user_id,
                &authority.tenant,
                &result.next_state,
                version,
                kinds,
                effects,
            )
            .await?;
        // Wake leased worker; host LISTEN (Pg) or test harness calls resume_run.
        self.store.notify_run_wake(run_id).await?;
        Ok(())
    }

    pub async fn resume_run(
        &self,
        run_id: &str,
        owner_id: &str,
    ) -> Result<DriverOutcome, AssistantTurnError> {
        // Load without actor first is forbidden by store; scan via control is host-owned.
        // Tests pass authority through start_turn path which already scoped the run.
        let (scope_key, actor_user_id, tenant, _version, state) =
            self.load_any_run(run_id).await?;
        let lease = self
            .store
            .acquire_lease(&scope_key, run_id, owner_id, 60)
            .await?;
        let lease_cell = Arc::new(Mutex::new(lease.clone()));
        let adapter = ScopedRunStore {
            store: Arc::clone(&self.store),
            scope_key: scope_key.clone(),
            actor_user_id: actor_user_id.clone(),
            tenant: tenant.clone(),
            lease: Arc::clone(&lease_cell),
        };
        let meta = AssistantRunMetadata::load_from(&state).map_err(AssistantTurnError::Invalid)?;
        let mut principal = AgentPrincipal::new(&actor_user_id, meta.permissions.clone());
        principal.identity.perm_version = meta.permission_version;
        principal
            .identity
            .attrs
            .insert("assistant.run_id".to_string(), run_id.to_string());
        principal
            .identity
            .attrs
            .insert("assistant.profile_id".to_string(), meta.profile_id.clone());
        principal.identity.attrs.insert(
            "assistant.conversation_id".to_string(),
            meta.conversation_id.clone(),
        );
        principal.identity.attrs.insert(
            AUDIENCE_ATTR.to_string(),
            meta.audience.as_str().to_string(),
        );
        if let Some(tid) = tenant.as_tenant_id() {
            principal
                .identity
                .attrs
                .insert("forge.tenant_id".to_string(), tid.as_str().to_string());
        }
        if let Ok(json) = serde_json::to_string(&meta.permissions) {
            principal
                .identity
                .attrs
                .insert(PERMISSIONS_ATTR.to_string(), json);
        }
        let audited_tools = crate::audit_registry::with_audit(&self.tools, Arc::clone(&self.audit));
        let mut driver = AgentDriver::new(
            Arc::clone(&self.model),
            audited_tools,
            Arc::clone(&self.attempts) as Arc<dyn ModelAttemptStore>,
            principal,
        );
        driver.limits = self.limits.clone();

        let events = StoreEventSink::new(
            Arc::clone(&self.store),
            run_id.to_string(),
            tenant.clone(),
            scope_key.clone(),
            actor_user_id.clone(),
            meta.conversation_id.clone(),
        );
        let control = StoreCancelControl {
            store: Arc::clone(&self.store),
            run_id: run_id.to_string(),
        };
        let cancel = Cancellation::new();

        let heartbeat = {
            let hb_store = Arc::clone(&self.store);
            let hb_lease = Arc::clone(&lease_cell);
            let hb_cancel = cancel.clone();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(20)) => {}
                        _ = hb_cancel.cancelled() => return,
                    }
                    let current = hb_lease.lock().expect("poison").clone();
                    match hb_store.renew_lease(&current, 60).await {
                        Ok(next) => {
                            *hb_lease.lock().expect("poison") = next;
                        }
                        Err(_) => {
                            hb_cancel.cancel();
                            return;
                        }
                    }
                }
            })
        };

        let outcome_result = driver
            .drive(
                &adapter,
                run_id,
                FencingToken::new(lease.fencing_token),
                &cancel,
                &control,
                &events,
            )
            .await;
        heartbeat.abort();
        let outcome =
            outcome_result.map_err(|e| AssistantTurnError::Driver(e.to_string()))?;

        let terminal = match &outcome {
            DriverOutcome::Finished => Some(AssistantRunEventKind::RunFinished),
            DriverOutcome::Cancelled => Some(AssistantRunEventKind::RunCancelled),
            DriverOutcome::Failed { code, message } => Some(AssistantRunEventKind::RunFailed {
                code: code.clone(),
                message: message.clone(),
            }),
            DriverOutcome::OutcomeUnknown { code } => Some(AssistantRunEventKind::RunFailed {
                code: "outcome_unknown".into(),
                message: code.clone(),
            }),
            _ => None,
        };

        if let Some(kind) = terminal {
            if let Some((_ver, final_state)) = self
                .store
                .load_run_state(&actor_user_id, &scope_key, run_id)
                .await?
            {
                let meta = AssistantRunMetadata::load_from(&final_state).unwrap_or_else(|_| {
                    AssistantRunMetadata {
                        actor_user_id: actor_user_id.clone(),
                        tenant: tenant.clone(),
                        scope_key: scope_key.clone(),
                        permission_version: 0,
                        permissions: Vec::new(),
                        allowed_tools: Vec::new(),
                        profile_id: String::new(),
                        audience: Audience::Operator,
                        conversation_id: final_state.conversation_id.clone(),
                    }
                });
                if !matches!(outcome, DriverOutcome::OutcomeUnknown { .. }) {
                    if let Some(mut thread) = self
                        .store
                        .load_thread(
                            &actor_user_id,
                            &scope_key,
                            meta.audience,
                            &final_state.conversation_id,
                        )
                        .await?
                    {
                        self.store.finish_turn(&mut thread, &final_state).await?;
                    }
                }
                let seq = self
                    .store
                    .events_after(&actor_user_id, &scope_key, run_id, 0, 10_000)
                    .await?
                    .last()
                    .map(|e| e.seq + 1)
                    .unwrap_or(1);
                self.store
                    .save_event(
                        AssistantRunEvent {
                            run_id: run_id.to_string(),
                            tenant: tenant.clone(),
                            scope_key: scope_key.clone(),
                            actor_user_id: actor_user_id.clone(),
                            conversation_id: final_state.conversation_id,
                            seq,
                            kind,
                            at_unix: now_unix(),
                        },
                        seq,
                    )
                    .await?;
            }
        }
        let lease = lease_cell.lock().expect("poison").clone();
        self.store.release_lease(&lease).await?;
        Ok(outcome)
    }

    pub async fn cancel(
        &self,
        authority: AssistantAuthority,
        run_id: &str,
    ) -> Result<(), AssistantTurnError> {
        let scope_key = authority.tenant.scope_key();
        self.store
            .request_cancel(&authority.actor_user_id, &scope_key, run_id)
            .await?;
        // Wake the lease owner so a paused/running driver observes the cancel.
        self.store.notify_run_wake(run_id).await?;
        Ok(())
    }

    pub async fn reconcile_unknown(
        &self,
        authority: AssistantAuthority,
        run_id: &str,
        tool_call_key: ToolCallKey,
        result: serde_json::Value,
    ) -> Result<(), AssistantTurnError> {
        let scope_key = authority.tenant.scope_key();
        let (version, mut state) = self
            .store
            .load_run_state(&authority.actor_user_id, &scope_key, run_id)
            .await?
            .ok_or(AssistantTurnError::NotFound)?;
        if let Some(rec) = state
            .tool_execution_ledger
            .records
            .get_mut(tool_call_key.as_str())
        {
            rec.status = forge_contracts::agent::ToolExecutionStatus::Reconciled;
            rec.result_or_error = Some(result);
        } else {
            return Err(AssistantTurnError::NotFound);
        }
        self.store
            .save_run_state(
                &scope_key,
                &authority.actor_user_id,
                &authority.tenant,
                &state,
                Some(version),
            )
            .await?;
        Ok(())
    }

    pub async fn abandon_unknown(
        &self,
        authority: AssistantAuthority,
        run_id: &str,
    ) -> Result<(), AssistantTurnError> {
        let scope_key = authority.tenant.scope_key();
        let (version, mut state) = self
            .store
            .load_run_state(&authority.actor_user_id, &scope_key, run_id)
            .await?
            .ok_or(AssistantTurnError::NotFound)?;
        state.status = AgentRunStatus::Failed;
        self.store
            .save_run_state(
                &scope_key,
                &authority.actor_user_id,
                &authority.tenant,
                &state,
                Some(version),
            )
            .await?;
        Ok(())
    }

    async fn load_any_run(
        &self,
        run_id: &str,
    ) -> Result<
        (
            String,
            String,
            forge_contracts::capability::TenantScope,
            u64,
            AgentRunState,
        ),
        AssistantTurnError,
    > {
        match self.store.resolve_run(run_id).await? {
            Some((ver, state, scope_key, actor, tenant)) => {
                Ok((scope_key, actor, tenant, ver, state))
            }
            None => Err(AssistantTurnError::NotFound),
        }
    }

}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct ScopedRunStore {
    store: Arc<dyn AssistantAgentStore>,
    scope_key: String,
    actor_user_id: String,
    tenant: forge_contracts::capability::TenantScope,
    lease: Arc<Mutex<RunLease>>,
}

impl AgentRunStore for ScopedRunStore {
    fn load_versioned<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Option<(AgentRunClaim, AgentRunState)>> {
        Box::pin(async move {
            match self
                .store
                .load_run_state(&self.actor_user_id, &self.scope_key, run_id)
                .await
            {
                Ok(Some((version, state))) => Ok(Some((
                    AgentRunClaim {
                        run_id: run_id.to_string(),
                        version,
                    },
                    state,
                ))),
                Ok(None) => Ok(None),
                Err(e) => Err(AgentContractError::Message(e.to_string())),
            }
        })
    }

    fn save_versioned<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        Box::pin(async move {
            let version = self
                .store
                .save_run_state(
                    &self.scope_key,
                    &self.actor_user_id,
                    &self.tenant,
                    state,
                    expected_version,
                )
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            Ok(AgentRunClaim {
                run_id: state.run_id.clone(),
                version,
            })
        })
    }

    fn save_versioned_with_events<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
        events: Vec<AgentStreamEvent>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        Box::pin(async move {
            let expected = expected_version.ok_or_else(|| {
                AgentContractError::Message("expected_version required with events".into())
            })?;
            let kinds = events
                .into_iter()
                .map(crate::events::project_event)
                .collect();
            let version = self
                .store
                .commit_transition_state(
                    &self.scope_key,
                    &self.actor_user_id,
                    &self.tenant,
                    state,
                    expected,
                    kinds,
                    Vec::new(),
                )
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            Ok(AgentRunClaim {
                run_id: state.run_id.clone(),
                version,
            })
        })
    }

    fn save_fenced<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: u64,
        fencing: FencingToken,
        events: Vec<AgentStreamEvent>,
        effects: Vec<PendingEffect>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        Box::pin(async move {
            let lease = self
                .lease
                .lock()
                .map_err(|_| AgentContractError::Message("lease poison".into()))?
                .clone();
            if lease.run_id != state.run_id || lease.fencing_token != fencing.get() {
                return Err(AgentContractError::Message("stale fencing token".into()));
            }
            self.store
                .validate_fencing(&lease)
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            let kinds = events
                .into_iter()
                .map(crate::events::project_event)
                .collect();
            let version = self
                .store
                .commit_transition_state(
                    &self.scope_key,
                    &self.actor_user_id,
                    &self.tenant,
                    state,
                    expected_version,
                    kinds,
                    effects,
                )
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            Ok(AgentRunClaim {
                run_id: state.run_id.clone(),
                version,
            })
        })
    }

    fn delete<'a>(&'a self, _run_id: &'a str) -> VersionedStoreFuture<'a, ()> {
        Box::pin(async move { Ok(()) })
    }
}

impl forge_agent::EffectOutbox for ScopedRunStore {
    fn claim_next_effect<'a>(
        &'a self,
        _run_id: &'a str,
        fencing: FencingToken,
    ) -> Pin<
        Box<
            dyn Future<Output = AgentContractResult<Option<PendingEffect>>> + Send + 'a,
        >,
    > {
        Box::pin(async move {
            let lease = self
                .lease
                .lock()
                .map_err(|_| AgentContractError::Message("lease poison".into()))?
                .clone();
            if lease.fencing_token != fencing.get() {
                return Err(AgentContractError::Message("stale fencing token".into()));
            }
            self.store
                .claim_next_effect(&lease)
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))
        })
    }

    fn finish_effect<'a>(
        &'a self,
        _run_id: &'a str,
        fencing: FencingToken,
        effect_id: &'a str,
        status: forge_contracts::agent::EffectStatus,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>> {
        Box::pin(async move {
            let lease = self
                .lease
                .lock()
                .map_err(|_| AgentContractError::Message("lease poison".into()))?
                .clone();
            if lease.fencing_token != fencing.get() {
                return Err(AgentContractError::Message("stale fencing token".into()));
            }
            self.store
                .finish_effect(&lease, effect_id, status)
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))
        })
    }
}

struct StoreCancelControl {
    store: Arc<dyn AssistantAgentStore>,
    run_id: String,
}

impl RunControl for StoreCancelControl {
    fn wait_cancelled<'a>(
        &'a self,
        _run_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.store
                .wait_cancel_requested(&self.run_id)
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))
        })
    }

    fn cancelled_now<'a>(
        &'a self,
        _run_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<bool>> + Send + 'a>> {
        Box::pin(async move {
            self.store
                .is_cancel_requested(&self.run_id)
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))
        })
    }
}

/// Helper for tests: build an authority fixture.
/// Empty streaming model that always replies "ok" (fixtures / KB-only boots).
pub struct StubStreamingModel;

impl forge_agent::ModelGateway for StubStreamingModel {
    fn complete<'a>(
        &'a self,
        _request: &'a forge_agent::ModelRequest,
    ) -> forge_agent::ModelFuture<'a> {
        Box::pin(async move {
            Ok(forge_agent::ModelResponse {
                message: forge_agent::AgentMessage::assistant("ok"),
                tool_calls: vec![],
                usage: forge_agent::TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            })
        })
    }
}

impl StreamingModelGateway for StubStreamingModel {
    fn stream_complete<'a>(
        &'a self,
        request: &'a forge_agent::ModelRequest,
    ) -> forge_agent::ModelTurnStream<'a> {
        Box::pin(futures_util::stream::once(async move {
            let response = forge_agent::ModelGateway::complete(self, request).await?;
            Ok(forge_agent::ModelTurnEvent::Completed(response))
        }))
    }
}

impl AssistantTurnService {
    /// Memory-backed stub for Module fixture boots that do not exercise turns.
    pub fn memory_stub() -> Self {
        Self::new(
            Arc::new(StubStreamingModel),
            ToolRegistry::new(),
            Arc::new(crate::agent_store::MemoryAssistantAgentStore::new()),
            Arc::new(crate::audit::MemoryAuditSink::new()),
        )
    }
}

pub fn test_authority(actor: &str, audience: Audience) -> AssistantAuthority {
    test_authority_with_tools(actor, audience, &[])
}

pub fn test_authority_with_tools(
    actor: &str,
    audience: Audience,
    tools: &[&str],
) -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: actor.into(),
        tenant: forge_contracts::capability::TenantScope::SingleTenant,
        permission_version: 1,
        permissions: vec!["*".into()],
        allowed_tools: tools.iter().map(|t| (*t).to_string()).collect(),
        profile_id: match audience {
            Audience::Operator => "operator".into(),
            Audience::Customer => "customer".into(),
        },
        audience,
    }
}

pub fn pending_approval_entry(tool_call_key: &ToolCallKey) -> ApprovalEntry {
    ApprovalEntry {
        tool_call_key: tool_call_key.clone(),
        decision: ApprovalDecision::Pending,
        reason: None,
        requested_at_unix: now_unix(),
        expires_at_unix: now_unix().saturating_add(900),
        decided_by_user_id: None,
    }
}
