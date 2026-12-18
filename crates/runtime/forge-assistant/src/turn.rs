//! Durable turn orchestration over AgentDriver + AssistantAgentStore (Task 9).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use forge_agent::{
    reduce, AgentDriver, AgentPrincipal, AgentRunState, AgentRunStatus, AgentRunStore,
    AgentTransition, DriverLimits, DriverOutcome, FencingToken, PendingEffect, RunControl,
    StreamingModelGateway, ToolCallKey, ToolRegistry,
};
use forge_contracts::agent::{
    AgentContractError, AgentContractResult, AgentMessage, AgentRole, AgentRunClaim,
    AgentStreamEvent, ApprovalDecision, ModelAttemptStore, VersionedStoreFuture,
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
use crate::history::{build_history, DEFAULT_HISTORY};
use crate::sources::{AUDIENCE_ATTR, PERMISSIONS_ATTR};
use crate::telemetry::{
    event_kind_label, safe_arc_telemetry, terminal_outcome_label, AssistantTelemetry, CostLookup,
};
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

/// Explicit context for accepting a turn (authority + prompt + message).
#[derive(Debug, Clone)]
pub struct TurnInput {
    pub authority: AssistantAuthority,
    pub conversation_id: String,
    pub message: String,
    /// Tenant-product instance this conversation is billed to, when the caller
    /// knows it (W7-3 metering context).
    pub tenant_product_id: Option<String>,
    pub page_context: Option<AssistantPageContext>,
    pub system_prompt: String,
    /// Optional client-supplied idempotency key for this turn accept.
    pub client_turn_id: Option<String>,
    /// When false (regenerate), do not persist a duplicate user message.
    pub append_user: bool,
}

#[derive(Clone)]
pub struct AssistantTurnService {
    pub model: Arc<dyn StreamingModelGateway>,
    pub tools: ToolRegistry,
    pub store: Arc<dyn AssistantAgentStore>,
    pub audit: Arc<dyn AssistantAuditSink>,
    pub limits: DriverLimits,
    pub attempts: Arc<dyn ModelAttemptStore>,
    telemetry: Option<Arc<dyn AssistantTelemetry>>,
    cost_lookup: Option<Arc<dyn CostLookup>>,
    ttft_started: Arc<Mutex<HashMap<String, Instant>>>,
    approval_started: Arc<Mutex<HashMap<String, Instant>>>,
}

impl AssistantTurnService {
    pub fn new(
        model: Arc<dyn StreamingModelGateway>,
        tools: ToolRegistry,
        store: Arc<dyn AssistantAgentStore>,
        audit: Arc<dyn AssistantAuditSink>,
        attempts: Arc<dyn ModelAttemptStore>,
    ) -> Self {
        Self {
            model,
            tools,
            store,
            audit,
            limits: DriverLimits::default(),
            attempts,
            telemetry: None,
            cost_lookup: None,
            ttft_started: Arc::new(Mutex::new(HashMap::new())),
            approval_started: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_telemetry(mut self, telemetry: Arc<dyn AssistantTelemetry>) -> Self {
        self.telemetry = Some(telemetry);
        self
    }

    pub fn with_cost_lookup(mut self, cost_lookup: Arc<dyn CostLookup>) -> Self {
        self.cost_lookup = Some(cost_lookup);
        self
    }

    fn observe_cost_from_state(&self, state: &forge_agent::AgentRunState) {
        let Some(lookup) = &self.cost_lookup else {
            return;
        };
        let Some(id) = state
            .metadata
            .get("last_invocation_id")
            .and_then(|v| v.as_str())
        else {
            return;
        };
        if let Some(micros) = lookup.cost_micros_for_invocation(id) {
            self.record_cost(micros);
        }
    }

    /// Record a terminal / duplicate-terminal observation (tests + hosts).
    pub fn record_terminal_outcome(&self, _run_id: &str, outcome: &'static str, written: bool) {
        if written {
            safe_arc_telemetry(&self.telemetry, |t| t.terminal(outcome));
        } else {
            safe_arc_telemetry(&self.telemetry, |t| t.duplicate_terminal());
        }
    }

    /// Record a recovery outcome (`resumed` / `failed` / …).
    pub fn record_recovery(&self, outcome: &'static str) {
        safe_arc_telemetry(&self.telemetry, |t| t.recovery(outcome));
    }

    /// Record model cost micros when the invocation ledger returns a known amount.
    pub fn record_cost(&self, micros: u64) {
        if micros > 0 {
            safe_arc_telemetry(&self.telemetry, |t| t.cost(micros));
        }
    }

    fn mark_ttft_start(&self, run_id: &str) {
        if let Ok(mut g) = self.ttft_started.lock() {
            g.insert(run_id.to_string(), Instant::now());
        }
    }

    fn observe_ttft_if_first(&self, run_id: &str) {
        let started = self
            .ttft_started
            .lock()
            .ok()
            .and_then(|mut g| g.remove(run_id));
        if let Some(started) = started {
            let secs = started.elapsed().as_secs_f64();
            safe_arc_telemetry(&self.telemetry, |t| t.ttft(secs));
        }
    }

    fn mark_approval_start(&self, run_id: &str) {
        if let Ok(mut g) = self.approval_started.lock() {
            g.entry(run_id.to_string()).or_insert_with(Instant::now);
        }
    }

    fn observe_approval_wait(&self, run_id: &str) {
        let started = self
            .approval_started
            .lock()
            .ok()
            .and_then(|mut g| g.remove(run_id));
        if let Some(started) = started {
            let secs = started.elapsed().as_secs_f64();
            safe_arc_telemetry(&self.telemetry, |t| t.approval_wait(secs));
        }
    }

    fn observe_event(&self, run_id: &str, kind: &AssistantRunEventKind) {
        let label = event_kind_label(kind);
        safe_arc_telemetry(&self.telemetry, |t| t.event_appended(label));
        if matches!(kind, AssistantRunEventKind::TextDelta { .. }) {
            self.observe_ttft_if_first(run_id);
        }
        if matches!(kind, AssistantRunEventKind::ApprovalRequired { .. }) {
            self.mark_approval_start(run_id);
        }
        if matches!(kind, AssistantRunEventKind::ApprovalDecided { .. }) {
            self.observe_approval_wait(run_id);
        }
    }

    /// Persist the turn accept (thread claim + RunStarted) without driving.
    /// HTTP hosts return this then resume under a lease; tests use [`Self::start_turn`].
    pub async fn accept_turn(&self, input: TurnInput) -> Result<TurnAccept, AssistantTurnError> {
        let TurnInput {
            authority,
            conversation_id,
            message,
            tenant_product_id,
            page_context: context,
            system_prompt,
            client_turn_id,
            append_user,
        } = input;
        if let Some(ctx) = &context {
            ctx.validate().map_err(AssistantTurnError::Invalid)?;
        }
        let scope_key = authority.tenant.scope_key();
        let client_turn_id = client_turn_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(ctid) = client_turn_id.as_deref() {
            if let Some(existing) = self
                .store
                .lookup_turn_dedupe(&scope_key, &authority.actor_user_id, &conversation_id, ctid)
                .await?
            {
                let status = self
                    .store
                    .load_run_state(&authority.actor_user_id, &scope_key, &existing)
                    .await?
                    .map(|(_, state)| state.status)
                    .unwrap_or(AgentRunStatus::AwaitingModel);
                return Ok(TurnAccept {
                    conversation_id,
                    run_id: existing,
                    status,
                });
            }
        }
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
                deleted_at_unix: None,
                updated_at_unix: 0,
            });
        if thread.version == 0 {
            thread.version = 1;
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
        let mut prior = self
            .store
            .load_recent_messages(
                &authority.actor_user_id,
                &scope_key,
                &conversation_id,
                DEFAULT_HISTORY.max_messages,
            )
            .await?;
        if !append_user {
            // Drop trailing assistant/tool rows so the model sees history ending
            // at the last user message (regenerate semantics).
            while prior.last().is_some_and(|m| m.role != AgentRole::User) {
                prior.pop();
            }
        }
        let history = build_history(prior, DEFAULT_HISTORY);
        let mut state = AgentRunState::with_history_and_system(
            run_id.clone(),
            conversation_id.clone(),
            message.clone(),
            history,
            Some(system_prompt),
            schemas,
        )
        .map_err(|e| AssistantTurnError::Invalid(e.to_string()))?;
        if !append_user {
            // Constructor always appends a user message; drop it so regenerate
            // reuses the already-persisted last user turn (history_len == len).
            let _ = state.messages.pop();
        }
        let limit_secs = self
            .limits
            .run_timeout
            .unwrap_or_else(|| std::time::Duration::from_secs(30 * 60))
            .as_secs();
        state.run_deadline_unix = Some(now_unix().saturating_add(limit_secs));
        if append_user {
            if let Some(ctx) = &context {
                // Insert after prior history and before the current user message so
                // history_len still marks the start of newly persisted messages.
                state.messages.insert(
                    state.history_len,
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
        }
        let meta = AssistantRunMetadata::from_authority(&authority, &conversation_id);
        meta.store_into(&mut state)
            .map_err(AssistantTurnError::Invalid)?;
        if let Some(tenant) = authority.tenant.as_tenant_id() {
            state
                .metadata
                .insert("tenant_id".into(), serde_json::json!(tenant.as_str()));
        }
        if let Some(tenant_product_id) = tenant_product_id.as_deref() {
            state.metadata.insert(
                "tenant_product_id".into(),
                serde_json::json!(tenant_product_id),
            );
        }
        state.metadata.insert(
            "actor_id".into(),
            serde_json::json!(authority.actor_user_id.clone()),
        );
        if let Some(deadline) = state.run_deadline_unix {
            state.metadata.insert(
                "deadline_unix_ms".into(),
                serde_json::json!(deadline.saturating_mul(1000)),
            );
        }
        let metadata = state.model_call_metadata();
        if let Some(request) = state.pending_model_call.as_mut() {
            request.metadata = metadata;
        }

        let expected = thread.version;
        self.store
            .create_run(
                &mut thread,
                expected,
                &state,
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
            )
            .await?;
        self.mark_ttft_start(&run_id);
        safe_arc_telemetry(&self.telemetry, |t| t.turn_started("accepted"));
        self.observe_event(&run_id, &AssistantRunEventKind::RunStarted);
        if let Some(ctid) = client_turn_id.as_deref() {
            // Best-effort record; a concurrent winner may already own the key —
            // return that run instead of the one we just created.
            if let Some(existing) = self
                .store
                .record_turn_dedupe(
                    &scope_key,
                    &authority.actor_user_id,
                    &conversation_id,
                    ctid,
                    &run_id,
                )
                .await?
            {
                let status = self
                    .store
                    .load_run_state(&authority.actor_user_id, &scope_key, &existing)
                    .await?
                    .map(|(_, state)| state.status)
                    .unwrap_or(AgentRunStatus::AwaitingModel);
                return Ok(TurnAccept {
                    conversation_id,
                    run_id: existing,
                    status,
                });
            }
        }

        Ok(TurnAccept {
            conversation_id,
            run_id,
            status: AgentRunStatus::AwaitingModel,
        })
    }

    /// Accept then drive to a terminal/pause status (deterministic tests).
    pub async fn start_turn(&self, input: TurnInput) -> Result<TurnAccept, AssistantTurnError> {
        let accept = self.accept_turn(input).await?;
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

    /// Re-run the last user message without appending a duplicate user row.
    pub async fn regenerate(
        &self,
        authority: AssistantAuthority,
        conversation_id: String,
        system_prompt: String,
    ) -> Result<TurnAccept, AssistantTurnError> {
        let scope_key = authority.tenant.scope_key();
        let thread = self
            .store
            .load_thread(
                &authority.actor_user_id,
                &scope_key,
                authority.audience,
                &conversation_id,
            )
            .await?
            .ok_or(AssistantTurnError::NotFound)?;
        if thread.active_run_id.is_some() {
            return Err(AssistantTurnError::Conflict(
                "conversation already has an active run".into(),
            ));
        }
        let last_user = self
            .store
            .load_last_user_message(&authority.actor_user_id, &scope_key, &conversation_id)
            .await?
            .ok_or_else(|| AssistantTurnError::Invalid("no user message to regenerate".into()))?;
        let message = message_payload_text(&last_user.payload).ok_or_else(|| {
            AssistantTurnError::Invalid("last user message has no text content".into())
        })?;
        self.accept_turn(TurnInput {
            authority,
            conversation_id,
            message,
            // Regeneration reuses the stored run; the product binding is not
            // re-derived here.
            tenant_product_id: None,
            page_context: None,
            system_prompt,
            client_turn_id: None,
            append_user: false,
        })
        .await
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
                if meta.profile_id != authority.profile_id || meta.audience != authority.audience {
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
            // TTL is expire-on-decide only (Plan B4): no background approval sweeper.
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

        let kinds: Vec<_> = result
            .events
            .into_iter()
            .map(crate::events::project_event)
            .collect();
        let effects =
            forge_agent::pending_effects_for(run_id, version.saturating_add(1), result.effects);
        self.store
            .commit_transition_state(
                &scope_key,
                &owner_user_id,
                &authority.tenant,
                &result.next_state,
                version,
                kinds.clone(),
                effects,
            )
            .await?;
        for kind in &kinds {
            self.observe_event(run_id, kind);
        }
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
        let (scope_key, actor_user_id, tenant, _version, state) = self.load_any_run(run_id).await?;
        let lease = self
            .store
            .acquire_lease(&scope_key, run_id, owner_id, 60)
            .await?;
        let lease_cell = Arc::new(Mutex::new(lease.clone()));
        let observer = {
            let svc = self.clone();
            Arc::new(move |rid: &str, kind: &AssistantRunEventKind| {
                svc.observe_event(rid, kind);
            }) as crate::events::EventAppendObserver
        };
        let adapter = ScopedRunStore {
            store: Arc::clone(&self.store),
            scope_key: scope_key.clone(),
            actor_user_id: actor_user_id.clone(),
            tenant: tenant.clone(),
            lease: Arc::clone(&lease_cell),
            on_appended: Some(observer),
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
            .insert("assistant.trace_id".to_string(), run_id.to_string());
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
            principal.identity.attrs.insert(
                forge_kernel::core::TENANT_ATTR.to_string(),
                tid.as_str().to_string(),
            );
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
            Arc::clone(&self.attempts),
            principal,
        );
        driver.limits = self.limits.clone();

        let observer = {
            let svc = self.clone();
            Arc::new(move |rid: &str, kind: &AssistantRunEventKind| {
                svc.observe_event(rid, kind);
            }) as crate::events::EventAppendObserver
        };
        let events = StoreEventSink::new(
            Arc::clone(&self.store),
            run_id.to_string(),
            tenant.clone(),
            scope_key.clone(),
            actor_user_id.clone(),
            meta.conversation_id.clone(),
        )
        .with_observer(observer);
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
        let outcome = match outcome_result {
            Ok(outcome) => outcome,
            Err(error) => {
                let lease = lease_cell.lock().expect("poison").clone();
                let _ = self.store.release_lease(&lease).await;
                return Err(AssistantTurnError::Driver(error.to_string()));
            }
        };

        let finalize_result: Result<(), AssistantTurnError> = async {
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
                    let meta = AssistantRunMetadata::load_from(&final_state)
                        .map_err(AssistantTurnError::Invalid)?;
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
                        let written = self
                            .store
                            .commit_terminal(&mut thread, &final_state, kind.clone())
                            .await?;
                        if let Some(outcome) = terminal_outcome_label(&kind) {
                            self.record_terminal_outcome(run_id, outcome, written);
                        }
                        if written {
                            self.observe_cost_from_state(&final_state);
                        }
                    }
                }
            }
            Ok(())
        }
        .await;
        let lease = lease_cell.lock().expect("poison").clone();
        let release_result = self.store.release_lease(&lease).await;
        finalize_result?;
        release_result?;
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
        if !forge_kernel::core::permissions_grant(
            authority.permissions.iter().map(String::as_str),
            PERMISSION_APPROVAL_REVIEW,
        ) {
            return Err(AssistantTurnError::Forbidden);
        }
        let scope_key = authority.tenant.scope_key();
        let (version, mut state) = self
            .store
            .load_run_state(&authority.actor_user_id, &scope_key, run_id)
            .await?
            .ok_or(AssistantTurnError::NotFound)?;
        if state.status != AgentRunStatus::OutcomeUnknown {
            return Err(AssistantTurnError::Conflict(
                "run is not outcome_unknown".into(),
            ));
        }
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
        if !forge_kernel::core::permissions_grant(
            authority.permissions.iter().map(String::as_str),
            PERMISSION_APPROVAL_REVIEW,
        ) {
            return Err(AssistantTurnError::Forbidden);
        }
        let scope_key = authority.tenant.scope_key();
        let (version, mut state) = self
            .store
            .load_run_state(&authority.actor_user_id, &scope_key, run_id)
            .await?
            .ok_or(AssistantTurnError::NotFound)?;
        if state.status != AgentRunStatus::OutcomeUnknown {
            return Err(AssistantTurnError::Conflict(
                "run is not outcome_unknown".into(),
            ));
        }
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
    on_appended: Option<crate::events::EventAppendObserver>,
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
            let kinds: Vec<_> = events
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
                    kinds.clone(),
                    Vec::new(),
                )
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            if let Some(obs) = &self.on_appended {
                for kind in &kinds {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        obs(&state.run_id, kind);
                    }));
                }
            }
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
            let kinds: Vec<_> = events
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
                    kinds.clone(),
                    effects,
                )
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            if let Some(obs) = &self.on_appended {
                for kind in &kinds {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        obs(&state.run_id, kind);
                    }));
                }
            }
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
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<Option<PendingEffect>>> + Send + 'a>> {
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

fn message_payload_text(payload: &serde_json::Value) -> Option<String> {
    if let Some(s) = payload.as_str() {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    if let Some(obj) = payload.as_object() {
        for key in ["content", "text", "message"] {
            if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
                let t = s.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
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
