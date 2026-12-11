//! Scoped assistant thread / run / event store (Task 8).

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use forge_contracts::agent::{
    AgentRole, AgentRunState, AgentRunStatus, EffectStatus, PendingEffect, ToolOrigin,
};
use forge_contracts::capability::{EffectClass, TenantScope};

use crate::profile::Audience;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Migration SQL for assistant-owned durable tables + scoped agent run columns.
pub const ASSISTANT_AGENT_SCHEMA_SQL: &str = r#"
ALTER TABLE forge_agent_runs
  ADD COLUMN IF NOT EXISTS tenant_id TEXT,
  ADD COLUMN IF NOT EXISTS scope_key TEXT NOT NULL DEFAULT 'single-tenant',
  ADD COLUMN IF NOT EXISTS actor_user_id TEXT NOT NULL DEFAULT '';

CREATE INDEX IF NOT EXISTS forge_agent_runs_scope_actor_idx
  ON forge_agent_runs (scope_key, actor_user_id, updated_at);

CREATE TABLE IF NOT EXISTS assistant_thread (
  conversation_id TEXT NOT NULL,
  actor_user_id TEXT NOT NULL,
  tenant_id TEXT,
  scope_key TEXT NOT NULL,
  audience TEXT NOT NULL,
  summary TEXT NOT NULL DEFAULT '',
  active_run_id TEXT,
  version BIGINT NOT NULL DEFAULT 1,
  updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (scope_key, actor_user_id, audience, conversation_id)
);

CREATE TABLE IF NOT EXISTS assistant_message (
  conversation_id TEXT NOT NULL,
  scope_key TEXT NOT NULL,
  actor_user_id TEXT NOT NULL,
  message_seq BIGINT NOT NULL,
  role TEXT NOT NULL,
  payload JSONB NOT NULL,
  run_id TEXT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (scope_key, actor_user_id, conversation_id, message_seq)
);

CREATE TABLE IF NOT EXISTS assistant_run_event (
  run_id TEXT NOT NULL,
  tenant_id TEXT,
  scope_key TEXT NOT NULL,
  actor_user_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL,
  seq BIGINT NOT NULL,
  kind TEXT NOT NULL,
  payload JSONB NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (run_id, seq)
);

CREATE TABLE IF NOT EXISTS assistant_run_seq (
  run_id TEXT PRIMARY KEY,
  next_seq BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS assistant_effect_outbox (
  effect_id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL,
  scope_key TEXT NOT NULL,
  transition_version BIGINT NOT NULL,
  sequence BIGINT NOT NULL,
  kind TEXT NOT NULL,
  payload JSONB NOT NULL,
  status TEXT NOT NULL,
  attempts INT NOT NULL DEFAULT 0,
  claimed_at TIMESTAMPTZ,
  finished_at TIMESTAMPTZ,
  UNIQUE (run_id, transition_version, sequence)
);

CREATE TABLE IF NOT EXISTS assistant_run_control (
  run_id TEXT PRIMARY KEY,
  tenant_id TEXT,
  scope_key TEXT NOT NULL,
  actor_user_id TEXT NOT NULL,
  cancel_requested BOOLEAN NOT NULL DEFAULT FALSE,
  requested_at TIMESTAMPTZ
);

CREATE TABLE IF NOT EXISTS assistant_run_lease (
  run_id TEXT PRIMARY KEY,
  scope_key TEXT NOT NULL,
  owner_id TEXT NOT NULL,
  fencing_token BIGINT NOT NULL,
  heartbeat_at TIMESTAMPTZ NOT NULL,
  expires_at TIMESTAMPTZ NOT NULL
);

CREATE TABLE IF NOT EXISTS assistant_model_attempt (
  run_id TEXT NOT NULL,
  turn INT NOT NULL,
  attempt_id TEXT NOT NULL,
  status TEXT NOT NULL,
  started_at TIMESTAMPTZ NOT NULL,
  finished_at TIMESTAMPTZ,
  PRIMARY KEY (run_id, attempt_id)
);
"#;

/// Content-free retention markers used to prevent backup restores from
/// resurrecting deleted assistant history.
pub const ASSISTANT_RETENTION_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS assistant_run_tombstone (
  run_id TEXT PRIMARY KEY,
  tenant_id TEXT,
  scope_key TEXT NOT NULL,
  actor_user_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL,
  terminal_status TEXT NOT NULL,
  audit_refs JSONB NOT NULL DEFAULT '{}'::jsonb,
  deleted_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
"#;

/// Idempotent turn-accept keys `(scope, actor, conversation, client_turn_id)`.
pub const ASSISTANT_TURN_DEDUPE_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS assistant_turn_dedupe (
  scope_key TEXT NOT NULL,
  actor_user_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL,
  client_turn_id TEXT NOT NULL,
  run_id TEXT NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (scope_key, actor_user_id, conversation_id, client_turn_id)
);
"#;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantThread {
    pub conversation_id: String,
    pub actor_user_id: String,
    pub tenant: TenantScope,
    pub scope_key: String,
    pub audience: Audience,
    pub summary: String,
    pub active_run_id: Option<String>,
    pub version: u64,
    /// Soft-delete tombstone (unix seconds). `None` = visible.
    #[serde(default)]
    pub deleted_at_unix: Option<u64>,
    /// Last activity (unix seconds); used for list ordering.
    #[serde(default)]
    pub updated_at_unix: u64,
}

/// Conversation list row for operator surfaces (Plan C Task C1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantThreadSummary {
    pub conversation_id: String,
    pub summary: String,
    pub updated_at_unix: u64,
    pub message_count: u64,
    pub active_run_id: Option<String>,
    pub active_run_status: Option<AgentRunStatus>,
}

/// Migration: soft-delete + list index for conversation management.
pub const ASSISTANT_THREAD_LIST_SCHEMA_SQL: &str = r#"
ALTER TABLE assistant_thread
  ADD COLUMN IF NOT EXISTS deleted_at_unix BIGINT NULL;

CREATE INDEX IF NOT EXISTS assistant_thread_list_idx
  ON assistant_thread (scope_key, actor_user_id, deleted_at_unix, updated_at DESC);
"#;

/// Operator thumbs feedback (Plan C Task C9). Unique per run + actor.
pub const ASSISTANT_FEEDBACK_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS assistant_feedback (
  run_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL,
  actor_user_id TEXT NOT NULL,
  scope_key TEXT NOT NULL,
  rating SMALLINT NOT NULL,
  comment TEXT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (run_id, actor_user_id)
);
CREATE INDEX IF NOT EXISTS assistant_feedback_scope_idx
  ON assistant_feedback (scope_key, created_at DESC);
"#;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantFeedback {
    pub run_id: String,
    pub conversation_id: String,
    pub actor_user_id: String,
    pub scope_key: String,
    pub rating: i16,
    pub comment: Option<String>,
    pub created_at_unix: u64,
}

/// Eval export row: rating + short summaries only (no prompts/secrets).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantFeedbackEvalRow {
    pub run_id: String,
    pub conversation_id: String,
    pub rating: i16,
    pub comment: Option<String>,
    pub input_summary: String,
    pub output_summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantMessage {
    pub conversation_id: String,
    pub scope_key: String,
    pub actor_user_id: String,
    pub message_seq: u64,
    pub role: AgentRole,
    pub payload: Value,
    pub run_id: Option<String>,
    pub at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantRunEvent {
    pub run_id: String,
    pub tenant: TenantScope,
    pub scope_key: String,
    pub actor_user_id: String,
    pub conversation_id: String,
    pub seq: u64,
    pub kind: AssistantRunEventKind,
    pub at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum AssistantRunEventKind {
    RunStarted,
    MessageStarted {
        attempt_id: String,
    },
    TextDelta {
        attempt_id: String,
        text: String,
    },
    MessageInterrupted {
        attempt_id: String,
    },
    MessageRestarted {
        attempt_id: String,
    },
    MessageCompleted {
        attempt_id: String,
    },
    ToolCallStarted {
        tool_call_key: String,
        tool: ToolOrigin,
    },
    ToolResult {
        tool_call_key: String,
        output: Value,
    },
    ApprovalRequired {
        tool_call_key: String,
        origin: ToolOrigin,
        effect: EffectClass,
        summary: String,
        arguments_preview: Value,
        expires_at_unix: u64,
    },
    ApprovalDecided {
        tool_call_key: String,
        approved: bool,
        decided_by_user_id: String,
    },
    RunFinished,
    RunCancelled,
    RunFailed {
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunLease {
    pub run_id: String,
    pub owner_id: String,
    pub fencing_token: u64,
    pub acquired_at_unix: u64,
    pub heartbeat_at_unix: u64,
    pub expires_at_unix: u64,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum AssistantStoreError {
    #[error("not found")]
    NotFound,
    #[error("forbidden")]
    Forbidden,
    #[error("version conflict: expected {expected}, found {actual}")]
    VersionConflict { expected: u64, actual: u64 },
    #[error("storage: {0}")]
    Storage(String),
}

pub type AssistantStoreFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, AssistantStoreError>> + Send + 'a>>;
pub type AssistantResolvedRun = (u64, AgentRunState, String, String, TenantScope);

pub trait AssistantAgentStore: Send + Sync {
    fn upsert_thread<'a>(
        &'a self,
        thread: AssistantThread,
    ) -> AssistantStoreFuture<'a, AssistantThread>;

    fn load_thread<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        audience: Audience,
        conversation_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantThread>>;

    /// Newest-first conversation list (excludes soft-deleted).
    fn list_threads<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        limit: usize,
        before_unix: Option<u64>,
    ) -> AssistantStoreFuture<'a, Vec<AssistantThreadSummary>> {
        Box::pin(async move {
            let _ = (scope_key, actor_user_id, audience, limit, before_unix);
            Ok(Vec::new())
        })
    }

    fn rename_thread<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        conversation_id: &'a str,
        summary: &'a str,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let _ = (scope_key, actor_user_id, audience, conversation_id, summary);
            Err(AssistantStoreError::NotFound)
        })
    }

    /// Soft-delete (tombstone). Idempotent when already deleted.
    fn delete_thread<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        conversation_id: &'a str,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let _ = (scope_key, actor_user_id, audience, conversation_id);
            Ok(())
        })
    }

    /// Upsert thumbs feedback for the actor who owns the run.
    fn upsert_feedback<'a>(
        &'a self,
        feedback: AssistantFeedback,
    ) -> AssistantStoreFuture<'a, AssistantFeedback> {
        Box::pin(async move {
            let _ = feedback;
            Err(AssistantStoreError::NotFound)
        })
    }

    fn get_feedback<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantFeedback>> {
        Box::pin(async move {
            let _ = (actor_user_id, scope_key, run_id);
            Ok(None)
        })
    }

    /// Sanitized eval export rows for a scope (no prompt/secret bodies).
    fn list_feedback_eval_rows<'a>(
        &'a self,
        scope_key: &'a str,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantFeedbackEvalRow>> {
        Box::pin(async move {
            let _ = (scope_key, limit);
            Ok(Vec::new())
        })
    }

    fn load_messages<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        conversation_id: &'a str,
        after_seq: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantMessage>>;

    /// Newest-first window of messages for turn context (ascending on return).
    fn load_recent_messages<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        conversation_id: &'a str,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantMessage>>;

    /// Newest user-role message for regenerate (excludes soft-deleted threads).
    fn load_last_user_message<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        conversation_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantMessage>> {
        Box::pin(async move {
            let msgs = self
                .load_recent_messages(actor_user_id, scope_key, conversation_id, 64)
                .await?;
            Ok(msgs
                .into_iter()
                .rev()
                .find(|m| m.role == AgentRole::User))
        })
    }

    fn append_message<'a>(
        &'a self,
        message: AssistantMessage,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantMessage>;

    fn claim_active_run<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        run_id: &'a str,
        expected_version: u64,
    ) -> AssistantStoreFuture<'a, ()>;

    /// Atomically claim the conversation and persist the initial run/event.
    fn create_run<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        expected_thread_version: u64,
        state: &'a AgentRunState,
        event: AssistantRunEvent,
    ) -> AssistantStoreFuture<'a, u64>;

    fn save_event<'a>(
        &'a self,
        event: AssistantRunEvent,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantRunEvent>;

    /// Allocate the next contiguous `seq` for the run (input `seq` ignored).
    fn append_event<'a>(
        &'a self,
        event: AssistantRunEvent,
    ) -> AssistantStoreFuture<'a, AssistantRunEvent>;

    fn events_after<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
        after_seq: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantRunEvent>>;

    fn finish_turn<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        state: &'a AgentRunState,
    ) -> AssistantStoreFuture<'a, ()>;

    /// Idempotent terminal commit: append new messages + clear active run +
    /// one terminal event. `Ok(false)` means a replayed no-op.
    fn commit_terminal<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        state: &'a AgentRunState,
        kind: AssistantRunEventKind,
    ) -> AssistantStoreFuture<'a, bool>;

    fn request_cancel<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, ()>;

    fn wait_cancel_requested<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, ()>;

    fn is_cancel_requested<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, bool>;

    fn acquire_lease<'a>(
        &'a self,
        scope_key: &'a str,
        run_id: &'a str,
        owner_id: &'a str,
        ttl_secs: u64,
    ) -> AssistantStoreFuture<'a, RunLease>;

    fn renew_lease<'a>(
        &'a self,
        lease: &'a RunLease,
        ttl_secs: u64,
    ) -> AssistantStoreFuture<'a, RunLease>;

    fn release_lease<'a>(&'a self, lease: &'a RunLease) -> AssistantStoreFuture<'a, ()>;

    fn validate_fencing<'a>(&'a self, lease: &'a RunLease) -> AssistantStoreFuture<'a, ()>;

    fn enqueue_effects<'a>(&'a self, effects: Vec<PendingEffect>) -> AssistantStoreFuture<'a, ()>;

    fn claim_next_effect<'a>(
        &'a self,
        lease: &'a RunLease,
    ) -> AssistantStoreFuture<'a, Option<PendingEffect>>;

    fn finish_effect<'a>(
        &'a self,
        lease: &'a RunLease,
        effect_id: &'a str,
        status: EffectStatus,
    ) -> AssistantStoreFuture<'a, ()>;

    /// Atomic state + events + effects commit (design D22/A40).
    fn commit_transition_state<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        tenant: &'a TenantScope,
        state: &'a AgentRunState,
        expected_version: u64,
        events: Vec<AssistantRunEventKind>,
        effects: Vec<PendingEffect>,
    ) -> AssistantStoreFuture<'a, u64>;

    fn save_run_state<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        tenant: &'a TenantScope,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> AssistantStoreFuture<'a, u64>;

    fn load_run_state<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<(u64, AgentRunState)>>;

    fn retain_terminal<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
        keep_audit_refs: bool,
    ) -> AssistantStoreFuture<'a, ()>;

    /// Terminal runs due for retention (`updated_at < cutoff`), excluding tombstones.
    fn list_due_terminal<'a>(
        &'a self,
        cutoff_unix: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantResolvedRun>> {
        Box::pin(async move {
            let _ = (cutoff_unix, limit);
            Ok(Vec::new())
        })
    }

    /// Look up a prior accept for `(scope, actor, conversation, client_turn_id)`.
    fn lookup_turn_dedupe<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        conversation_id: &'a str,
        client_turn_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<String>> {
        Box::pin(async move {
            let _ = (scope_key, actor_user_id, conversation_id, client_turn_id);
            Ok(None)
        })
    }

    /// Record a turn-accept idempotency key. Returns `Some(existing_run_id)` when
    /// the key already belonged to another run (`ON CONFLICT DO NOTHING` semantics).
    fn record_turn_dedupe<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        conversation_id: &'a str,
        client_turn_id: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<String>> {
        Box::pin(async move {
            let _ = (
                scope_key,
                actor_user_id,
                conversation_id,
                client_turn_id,
                run_id,
            );
            Ok(None)
        })
    }

    /// True when a retention tombstone exists for `run_id` (blocks restore).
    fn has_tombstone<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, bool> {
        Box::pin(async move {
            let _ = run_id;
            Ok(false)
        })
    }

    /// Host/resume helper: resolve scope + actor for a run id when known from control plane.
    fn resolve_run<'a>(
        &'a self,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantResolvedRun>> {
        Box::pin(async move {
            let _ = run_id;
            Ok(None)
        })
    }

    /// Expired leases for recovery ticks (default: none).
    fn list_expired_leases<'a>(
        &'a self,
        now_unix: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<RunLease>> {
        Box::pin(async move {
            let _ = (now_unix, limit);
            Ok(Vec::new())
        })
    }

    /// Non-terminal runs with no live lease, stale for at least `stale_after_secs`.
    fn list_resumable_runs<'a>(
        &'a self,
        now_unix: u64,
        stale_after_secs: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<String>> {
        Box::pin(async move {
            let _ = (now_unix, stale_after_secs, limit);
            Ok(Vec::new())
        })
    }

    /// Mark stale in-flight outbox rows as unknown (default: no-op).
    fn mark_inflight_effects_unknown<'a>(
        &'a self,
        older_than_unix: u64,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            let _ = older_than_unix;
            Ok(0)
        })
    }

    /// Mark stale in-flight model attempts interrupted (default: no-op).
    fn mark_inflight_attempts_interrupted<'a>(
        &'a self,
        older_than_unix: u64,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            let _ = older_than_unix;
            Ok(0)
        })
    }

    /// Wake a leased worker for `run_id` (Pg: `NOTIFY`; memory: no-op).
    /// Approval/cancel paths call this; event append must not.
    fn notify_run_wake<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let _ = run_id;
            Ok(())
        })
    }
}

fn summarize_for_eval(text: &str) -> String {
    const MAX: usize = 160;
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= MAX {
        return trimmed.to_string();
    }
    trimmed.chars().take(MAX).collect::<String>() + "…"
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn thread_key(scope_key: &str, actor: &str, audience: Audience, conversation_id: &str) -> String {
    format!(
        "{scope_key}|{actor}|{}|{conversation_id}",
        audience.as_str()
    )
}

fn thread_is_deleted(
    g: &Inner,
    scope_key: &str,
    actor_user_id: &str,
    conversation_id: &str,
) -> bool {
    let mut saw = false;
    let mut any_live = false;
    for t in g.threads.values() {
        if t.scope_key == scope_key
            && t.actor_user_id == actor_user_id
            && t.conversation_id == conversation_id
        {
            saw = true;
            if t.deleted_at_unix.is_none() {
                any_live = true;
            }
        }
    }
    saw && !any_live
}

#[derive(Default)]
struct Inner {
    threads: HashMap<String, AssistantThread>,
    messages: BTreeMap<(String, String, String, u64), AssistantMessage>,
    events: BTreeMap<(String, u64), AssistantRunEvent>,
    /// Next seq to allocate per run (after RunStarted at seq 1, starts at 2).
    seqs: HashMap<String, u64>,
    runs: HashMap<String, (u64, AgentRunState, String, String, TenantScope)>,
    /// Last touch time per run (unix seconds) for retention sweep.
    run_updated_at: HashMap<String, u64>,
    leases: HashMap<String, RunLease>,
    controls: HashMap<String, (String, String, bool)>,
    effects: HashMap<String, PendingEffect>,
    effect_order: Vec<String>,
    audit_refs: HashMap<String, Value>,
    /// Content-free retention markers: run_id -> (scope, actor, conversation, status).
    tombstones: HashMap<String, (String, String, String, String)>,
    /// (scope, actor, conversation, client_turn_id) -> run_id
    turn_dedupe: HashMap<(String, String, String, String), String>,
    /// (run_id, actor_user_id) -> feedback
    feedback: HashMap<(String, String), AssistantFeedback>,
}

/// In-memory store used by unit tests and non-PG hosts.
#[derive(Clone, Default)]
pub struct MemoryAssistantAgentStore {
    inner: Arc<Mutex<Inner>>,
    pub fail_event_insert: Arc<Mutex<bool>>,
    pub fail_run_update: Arc<Mutex<bool>>,
}

impl MemoryAssistantAgentStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_fail_event_insert(&self, fail: bool) {
        *self.fail_event_insert.lock().expect("poison") = fail;
    }

    pub fn set_fail_run_update(&self, fail: bool) {
        *self.fail_run_update.lock().expect("poison") = fail;
    }

    pub fn expire_lease_now(&self, run_id: &str) {
        let mut g = self.inner.lock().expect("poison");
        if let Some(lease) = g.leases.get_mut(run_id) {
            lease.expires_at_unix = 0;
        }
    }

    /// Test helper: backdate a run's retention clock.
    pub fn set_run_updated_at(&self, run_id: &str, unix: u64) {
        let mut g = self.inner.lock().expect("poison");
        g.run_updated_at.insert(run_id.to_string(), unix);
    }

    /// Test helper: set thread list ordering clock.
    pub fn set_thread_updated_at(
        &self,
        scope_key: &str,
        actor: &str,
        audience: Audience,
        conversation_id: &str,
        unix: u64,
    ) {
        let mut g = self.inner.lock().expect("poison");
        let key = thread_key(scope_key, actor, audience, conversation_id);
        if let Some(t) = g.threads.get_mut(&key) {
            t.updated_at_unix = unix;
        }
    }
}

impl AssistantAgentStore for MemoryAssistantAgentStore {
    fn upsert_thread<'a>(
        &'a self,
        thread: AssistantThread,
    ) -> AssistantStoreFuture<'a, AssistantThread> {
        Box::pin(async move {
            let key = thread_key(
                &thread.scope_key,
                &thread.actor_user_id,
                thread.audience,
                &thread.conversation_id,
            );
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let mut stored = thread.clone();
            if stored.updated_at_unix == 0 {
                stored.updated_at_unix = now_unix();
            }
            g.threads.insert(key, stored.clone());
            Ok(stored)
        })
    }

    fn load_thread<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        audience: Audience,
        conversation_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantThread>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = thread_key(scope_key, actor_user_id, audience, conversation_id);
            Ok(g
                .threads
                .get(&key)
                .filter(|t| t.deleted_at_unix.is_none())
                .cloned())
        })
    }

    fn list_threads<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        limit: usize,
        before_unix: Option<u64>,
    ) -> AssistantStoreFuture<'a, Vec<AssistantThreadSummary>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let mut rows: Vec<_> = g
                .threads
                .values()
                .filter(|t| {
                    t.scope_key == scope_key
                        && t.actor_user_id == actor_user_id
                        && t.audience == audience
                        && t.deleted_at_unix.is_none()
                        && before_unix
                            .map(|before| t.updated_at_unix < before)
                            .unwrap_or(true)
                })
                .cloned()
                .collect();
            rows.sort_by(|a, b| {
                b.updated_at_unix
                    .cmp(&a.updated_at_unix)
                    .then_with(|| b.conversation_id.cmp(&a.conversation_id))
            });
            let limit = if limit == 0 { 50 } else { limit.min(100) };
            let mut out = Vec::with_capacity(limit.min(rows.len()));
            for t in rows.into_iter().take(limit) {
                let message_count = g
                    .messages
                    .keys()
                    .filter(|(sk, actor, cid, _)| {
                        sk == &t.scope_key
                            && actor == &t.actor_user_id
                            && cid == &t.conversation_id
                    })
                    .count() as u64;
                let active_run_status = t.active_run_id.as_ref().and_then(|run_id| {
                    g.runs
                        .get(run_id)
                        .map(|(_, state, _, _, _)| state.status.clone())
                });
                out.push(AssistantThreadSummary {
                    conversation_id: t.conversation_id,
                    summary: t.summary,
                    updated_at_unix: t.updated_at_unix,
                    message_count,
                    active_run_id: t.active_run_id,
                    active_run_status,
                });
            }
            Ok(out)
        })
    }

    fn rename_thread<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        conversation_id: &'a str,
        summary: &'a str,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = thread_key(scope_key, actor_user_id, audience, conversation_id);
            let stored = g
                .threads
                .get_mut(&key)
                .ok_or(AssistantStoreError::NotFound)?;
            if stored.deleted_at_unix.is_some() {
                return Err(AssistantStoreError::NotFound);
            }
            stored.summary = summary.to_string();
            stored.version = stored.version.saturating_add(1);
            stored.updated_at_unix = now_unix();
            Ok(())
        })
    }

    fn delete_thread<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        audience: Audience,
        conversation_id: &'a str,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = thread_key(scope_key, actor_user_id, audience, conversation_id);
            let Some(stored) = g.threads.get_mut(&key) else {
                return Ok(());
            };
            if stored.deleted_at_unix.is_none() {
                stored.deleted_at_unix = Some(now_unix());
                stored.version = stored.version.saturating_add(1);
                stored.active_run_id = None;
            }
            Ok(())
        })
    }

    fn upsert_feedback<'a>(
        &'a self,
        feedback: AssistantFeedback,
    ) -> AssistantStoreFuture<'a, AssistantFeedback> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let Some((_ver, state, scope, actor, _tenant)) = g.runs.get(&feedback.run_id) else {
                return Err(AssistantStoreError::NotFound);
            };
            if scope != &feedback.scope_key || actor != &feedback.actor_user_id {
                return Err(AssistantStoreError::Forbidden);
            }
            if state.conversation_id != feedback.conversation_id {
                return Err(AssistantStoreError::NotFound);
            }
            let key = (feedback.run_id.clone(), feedback.actor_user_id.clone());
            g.feedback.insert(key, feedback.clone());
            Ok(feedback)
        })
    }

    fn get_feedback<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantFeedback>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let Some((_ver, _state, scope, actor, _tenant)) = g.runs.get(run_id) else {
                return Ok(None);
            };
            if scope != scope_key || actor != actor_user_id {
                return Err(AssistantStoreError::Forbidden);
            }
            Ok(g.feedback
                .get(&(run_id.to_string(), actor_user_id.to_string()))
                .cloned())
        })
    }

    fn list_feedback_eval_rows<'a>(
        &'a self,
        scope_key: &'a str,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantFeedbackEvalRow>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let mut rows: Vec<AssistantFeedbackEvalRow> = g
                .feedback
                .values()
                .filter(|f| f.scope_key == scope_key)
                .map(|f| {
                    let (input, output) = g
                        .runs
                        .get(&f.run_id)
                        .map(|(_, state, _, _, _)| {
                            (
                                summarize_for_eval(&state.input),
                                summarize_for_eval(state.last_output.as_deref().unwrap_or("")),
                            )
                        })
                        .unwrap_or_else(|| (String::new(), String::new()));
                    AssistantFeedbackEvalRow {
                        run_id: f.run_id.clone(),
                        conversation_id: f.conversation_id.clone(),
                        rating: f.rating,
                        comment: f.comment.clone(),
                        input_summary: input,
                        output_summary: output,
                    }
                })
                .collect();
            rows.sort_by(|a, b| b.run_id.cmp(&a.run_id));
            rows.truncate(limit.max(1));
            Ok(rows)
        })
    }

    fn load_messages<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        conversation_id: &'a str,
        after_seq: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantMessage>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            if thread_is_deleted(&g, scope_key, actor_user_id, conversation_id) {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            for ((sk, actor, cid, seq), msg) in g.messages.iter() {
                if sk == scope_key
                    && actor == actor_user_id
                    && cid == conversation_id
                    && *seq > after_seq
                {
                    out.push(msg.clone());
                    if out.len() >= limit {
                        break;
                    }
                }
            }
            Ok(out)
        })
    }

    fn load_recent_messages<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        conversation_id: &'a str,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantMessage>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            if thread_is_deleted(&g, scope_key, actor_user_id, conversation_id) {
                return Ok(Vec::new());
            }
            let mut out: Vec<AssistantMessage> = g
                .messages
                .iter()
                .filter(|((sk, actor, cid, _), _)| {
                    sk == scope_key && actor == actor_user_id && cid == conversation_id
                })
                .map(|(_, msg)| msg.clone())
                .collect();
            out.sort_by_key(|m| m.message_seq);
            if out.len() > limit {
                out = out.split_off(out.len() - limit);
            }
            Ok(out)
        })
    }

    fn append_message<'a>(
        &'a self,
        message: AssistantMessage,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantMessage> {
        Box::pin(async move {
            if message.message_seq != expected_seq {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: message.message_seq,
                });
            }
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = (
                message.scope_key.clone(),
                message.actor_user_id.clone(),
                message.conversation_id.clone(),
                message.message_seq,
            );
            if g.messages.contains_key(&key) {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: expected_seq,
                });
            }
            let next_expected = g
                .messages
                .keys()
                .filter(|(sk, actor, cid, _)| {
                    sk == &message.scope_key
                        && actor == &message.actor_user_id
                        && cid == &message.conversation_id
                })
                .map(|(_, _, _, seq)| *seq)
                .max()
                .map(|s| s + 1)
                .unwrap_or(1);
            if expected_seq != next_expected {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: next_expected,
                });
            }
            g.messages.insert(key, message.clone());
            Ok(message)
        })
    }

    fn claim_active_run<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        run_id: &'a str,
        expected_version: u64,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = thread_key(
                &thread.scope_key,
                &thread.actor_user_id,
                thread.audience,
                &thread.conversation_id,
            );
            let stored = g
                .threads
                .get_mut(&key)
                .ok_or(AssistantStoreError::NotFound)?;
            if stored.deleted_at_unix.is_some() {
                return Err(AssistantStoreError::NotFound);
            }
            if stored.version != expected_version {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_version,
                    actual: stored.version,
                });
            }
            if let Some(active) = &stored.active_run_id {
                if active != run_id {
                    return Err(AssistantStoreError::VersionConflict {
                        expected: expected_version,
                        actual: stored.version,
                    });
                }
            }
            stored.active_run_id = Some(run_id.to_string());
            stored.version = stored.version.saturating_add(1);
            stored.updated_at_unix = now_unix();
            thread.active_run_id = stored.active_run_id.clone();
            thread.version = stored.version;
            thread.updated_at_unix = stored.updated_at_unix;
            Ok(())
        })
    }

    fn create_run<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        expected_thread_version: u64,
        state: &'a AgentRunState,
        event: AssistantRunEvent,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            if *self.fail_event_insert.lock().expect("poison")
                || *self.fail_run_update.lock().expect("poison")
            {
                return Err(AssistantStoreError::Storage(
                    "forced initial run commit failure".into(),
                ));
            }
            if event.seq != 1
                || event.run_id != state.run_id
                || event.conversation_id != thread.conversation_id
                || event.scope_key != thread.scope_key
                || event.actor_user_id != thread.actor_user_id
                || event.tenant != thread.tenant
            {
                return Err(AssistantStoreError::Storage(
                    "initial event does not match run/thread scope".into(),
                ));
            }
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = thread_key(
                &thread.scope_key,
                &thread.actor_user_id,
                thread.audience,
                &thread.conversation_id,
            );
            if g.runs.contains_key(&state.run_id)
                || g.events.contains_key(&(event.run_id.clone(), event.seq))
            {
                return Err(AssistantStoreError::VersionConflict {
                    expected: 0,
                    actual: 1,
                });
            }
            if !g.threads.contains_key(&key) {
                if expected_thread_version != 1 {
                    return Err(AssistantStoreError::NotFound);
                }
                g.threads.insert(key.clone(), thread.clone());
            }
            let stored = g
                .threads
                .get_mut(&key)
                .ok_or(AssistantStoreError::NotFound)?;
            if stored.version != expected_thread_version {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_thread_version,
                    actual: stored.version,
                });
            }
            if stored.active_run_id.is_some() {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_thread_version,
                    actual: stored.version,
                });
            }
            stored.active_run_id = Some(state.run_id.clone());
            stored.version = stored.version.saturating_add(1);
            thread.active_run_id = stored.active_run_id.clone();
            thread.version = stored.version;
            g.runs.insert(
                state.run_id.clone(),
                (
                    1,
                    state.clone(),
                    thread.scope_key.clone(),
                    thread.actor_user_id.clone(),
                    thread.tenant.clone(),
                ),
            );
            g.run_updated_at
                .insert(state.run_id.clone(), now_unix());
            g.controls.entry(state.run_id.clone()).or_insert((
                thread.scope_key.clone(),
                thread.actor_user_id.clone(),
                false,
            ));
            g.events.insert((event.run_id.clone(), event.seq), event);
            g.seqs.insert(state.run_id.clone(), 2);
            Ok(1)
        })
    }

    fn save_event<'a>(
        &'a self,
        event: AssistantRunEvent,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantRunEvent> {
        // Compatibility shim: prefer append_event for new call sites.
        Box::pin(async move {
            let saved = self.append_event(event).await?;
            if saved.seq != expected_seq {
                return Err(AssistantStoreError::VersionConflict {
                    expected: expected_seq,
                    actual: saved.seq,
                });
            }
            Ok(saved)
        })
    }

    fn append_event<'a>(
        &'a self,
        mut event: AssistantRunEvent,
    ) -> AssistantStoreFuture<'a, AssistantRunEvent> {
        Box::pin(async move {
            if *self.fail_event_insert.lock().expect("poison") {
                return Err(AssistantStoreError::Storage(
                    "forced event insert failure".into(),
                ));
            }
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let next = *g.seqs.entry(event.run_id.clone()).or_insert(2);
            event.seq = next;
            g.seqs.insert(event.run_id.clone(), next.saturating_add(1));
            if g.events.contains_key(&(event.run_id.clone(), event.seq)) {
                return Err(AssistantStoreError::VersionConflict {
                    expected: event.seq,
                    actual: event.seq,
                });
            }
            g.events
                .insert((event.run_id.clone(), event.seq), event.clone());
            Ok(event)
        })
    }

    fn events_after<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
        after_seq: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantRunEvent>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let mut out = Vec::new();
            for ((rid, seq), ev) in g.events.iter() {
                if rid == run_id
                    && *seq > after_seq
                    && ev.actor_user_id == actor_user_id
                    && ev.scope_key == scope_key
                {
                    out.push(ev.clone());
                    if out.len() >= limit {
                        break;
                    }
                }
            }
            Ok(out)
        })
    }

    fn finish_turn<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        state: &'a AgentRunState,
    ) -> AssistantStoreFuture<'a, ()> {
        // Temporary shim until callers migrate fully to commit_terminal.
        Box::pin(async move {
            let _ = self
                .commit_terminal(thread, state, AssistantRunEventKind::RunFinished)
                .await?;
            Ok(())
        })
    }

    fn commit_terminal<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        state: &'a AgentRunState,
        kind: AssistantRunEventKind,
    ) -> AssistantStoreFuture<'a, bool> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = thread_key(
                &thread.scope_key,
                &thread.actor_user_id,
                thread.audience,
                &thread.conversation_id,
            );
            let stored = g
                .threads
                .get(&key)
                .ok_or(AssistantStoreError::NotFound)?
                .clone();
            let already_terminal = g.events.values().any(|ev| {
                ev.run_id == state.run_id
                    && matches!(
                        ev.kind,
                        AssistantRunEventKind::RunFinished
                            | AssistantRunEventKind::RunCancelled
                            | AssistantRunEventKind::RunFailed { .. }
                    )
            });
            if stored.active_run_id.as_deref() != Some(state.run_id.as_str()) && already_terminal {
                thread.version = stored.version;
                thread.active_run_id = stored.active_run_id.clone();
                thread.summary = stored.summary.clone();
                return Ok(false);
            }
            if !g.threads.contains_key(&key) {
                return Err(AssistantStoreError::NotFound);
            }
            let next_seq = g
                .messages
                .keys()
                .filter(|(sk, actor, cid, _)| {
                    sk == &thread.scope_key
                        && actor == &thread.actor_user_id
                        && cid == &thread.conversation_id
                })
                .map(|(_, _, _, seq)| *seq)
                .max()
                .unwrap_or(0);
            let new_messages = state.messages.get(state.history_len..).unwrap_or(&[]);
            for (seq, msg) in (next_seq.saturating_add(1)..).zip(new_messages) {
                let am = AssistantMessage {
                    conversation_id: thread.conversation_id.clone(),
                    scope_key: thread.scope_key.clone(),
                    actor_user_id: thread.actor_user_id.clone(),
                    message_seq: seq,
                    role: msg.role,
                    payload: serde_json::to_value(msg)
                        .map_err(|e| AssistantStoreError::Storage(e.to_string()))?,
                    run_id: Some(state.run_id.clone()),
                    at_unix: now_unix(),
                };
                g.messages.insert(
                    (
                        am.scope_key.clone(),
                        am.actor_user_id.clone(),
                        am.conversation_id.clone(),
                        am.message_seq,
                    ),
                    am,
                );
            }
            let stored = g
                .threads
                .get_mut(&key)
                .ok_or(AssistantStoreError::NotFound)?;
            stored.active_run_id = None;
            stored.version = stored.version.saturating_add(1);
            stored.summary = format!("run {} finished", state.run_id);
            stored.updated_at_unix = now_unix();
            thread.active_run_id = None;
            thread.version = stored.version;
            thread.summary = stored.summary.clone();
            thread.updated_at_unix = stored.updated_at_unix;

            if already_terminal {
                return Ok(false);
            }
            let seq = *g.seqs.entry(state.run_id.clone()).or_insert(2);
            g.seqs
                .insert(state.run_id.clone(), seq.saturating_add(1));
            let event = AssistantRunEvent {
                run_id: state.run_id.clone(),
                tenant: thread.tenant.clone(),
                scope_key: thread.scope_key.clone(),
                actor_user_id: thread.actor_user_id.clone(),
                conversation_id: thread.conversation_id.clone(),
                seq,
                kind,
                at_unix: now_unix(),
            };
            g.events
                .insert((event.run_id.clone(), event.seq), event);
            Ok(true)
        })
    }

    fn request_cancel<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            if let Some((sk, actor, _)) = g.controls.get(run_id) {
                if sk != scope_key || actor != actor_user_id {
                    return Err(AssistantStoreError::Forbidden);
                }
            }
            g.controls.insert(
                run_id.to_string(),
                (scope_key.to_string(), actor_user_id.to_string(), true),
            );
            Ok(())
        })
    }

    fn is_cancel_requested<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, bool> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            Ok(g.controls.get(run_id).is_some_and(|(_, _, c)| *c))
        })
    }

    fn wait_cancel_requested<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            loop {
                {
                    let g = self
                        .inner
                        .lock()
                        .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
                    if g.controls.get(run_id).is_some_and(|(_, _, c)| *c) {
                        return Ok(());
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
    }

    fn acquire_lease<'a>(
        &'a self,
        scope_key: &'a str,
        run_id: &'a str,
        owner_id: &'a str,
        ttl_secs: u64,
    ) -> AssistantStoreFuture<'a, RunLease> {
        Box::pin(async move {
            let now = now_unix();
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            if let Some(existing) = g.leases.get(run_id) {
                if existing.expires_at_unix > now && existing.owner_id != owner_id {
                    return Err(AssistantStoreError::VersionConflict {
                        expected: existing.fencing_token,
                        actual: existing.fencing_token,
                    });
                }
                let next_token = existing.fencing_token.saturating_add(1);
                let lease = RunLease {
                    run_id: run_id.to_string(),
                    owner_id: owner_id.to_string(),
                    fencing_token: next_token,
                    acquired_at_unix: now,
                    heartbeat_at_unix: now,
                    expires_at_unix: now.saturating_add(ttl_secs),
                };
                g.leases.insert(run_id.to_string(), lease.clone());
                let _ = scope_key;
                return Ok(lease);
            }
            let lease = RunLease {
                run_id: run_id.to_string(),
                owner_id: owner_id.to_string(),
                fencing_token: 1,
                acquired_at_unix: now,
                heartbeat_at_unix: now,
                expires_at_unix: now.saturating_add(ttl_secs),
            };
            let _ = scope_key;
            g.leases.insert(run_id.to_string(), lease.clone());
            Ok(lease)
        })
    }

    fn renew_lease<'a>(
        &'a self,
        lease: &'a RunLease,
        ttl_secs: u64,
    ) -> AssistantStoreFuture<'a, RunLease> {
        Box::pin(async move {
            let now = now_unix();
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let current = g
                .leases
                .get_mut(&lease.run_id)
                .ok_or(AssistantStoreError::NotFound)?;
            if current.fencing_token != lease.fencing_token || current.owner_id != lease.owner_id {
                return Err(AssistantStoreError::Forbidden);
            }
            current.heartbeat_at_unix = now;
            current.expires_at_unix = now.saturating_add(ttl_secs);
            Ok(current.clone())
        })
    }

    fn release_lease<'a>(&'a self, lease: &'a RunLease) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            match g.leases.get(&lease.run_id) {
                Some(current)
                    if current.fencing_token == lease.fencing_token
                        && current.owner_id == lease.owner_id =>
                {
                    g.leases.remove(&lease.run_id);
                    Ok(())
                }
                Some(_) => Err(AssistantStoreError::Forbidden),
                None => Ok(()),
            }
        })
    }

    fn validate_fencing<'a>(&'a self, lease: &'a RunLease) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            match g.leases.get(&lease.run_id) {
                Some(current)
                    if current.fencing_token == lease.fencing_token
                        && current.owner_id == lease.owner_id
                        && current.expires_at_unix > now_unix() =>
                {
                    Ok(())
                }
                _ => Err(AssistantStoreError::Forbidden),
            }
        })
    }

    fn enqueue_effects<'a>(&'a self, effects: Vec<PendingEffect>) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            for effect in effects {
                if g.effects.contains_key(&effect.effect_id) {
                    return Err(AssistantStoreError::VersionConflict {
                        expected: effect.sequence,
                        actual: effect.sequence,
                    });
                }
                g.effect_order.push(effect.effect_id.clone());
                g.effects.insert(effect.effect_id.clone(), effect);
            }
            Ok(())
        })
    }

    fn claim_next_effect<'a>(
        &'a self,
        lease: &'a RunLease,
    ) -> AssistantStoreFuture<'a, Option<PendingEffect>> {
        Box::pin(async move {
            self.validate_fencing(lease).await?;
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            for id in g.effect_order.clone() {
                if let Some(effect) = g.effects.get_mut(&id) {
                    if effect.run_id == lease.run_id && effect.status == EffectStatus::Pending {
                        effect.status = EffectStatus::InFlight;
                        effect.attempts = effect.attempts.saturating_add(1);
                        return Ok(Some(effect.clone()));
                    }
                }
            }
            Ok(None)
        })
    }

    fn finish_effect<'a>(
        &'a self,
        lease: &'a RunLease,
        effect_id: &'a str,
        status: EffectStatus,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            self.validate_fencing(lease).await?;
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let effect = g
                .effects
                .get_mut(effect_id)
                .ok_or(AssistantStoreError::NotFound)?;
            if effect.run_id != lease.run_id {
                return Err(AssistantStoreError::Forbidden);
            }
            effect.status = status;
            Ok(())
        })
    }

    fn commit_transition_state<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        tenant: &'a TenantScope,
        state: &'a AgentRunState,
        expected_version: u64,
        events: Vec<AssistantRunEventKind>,
        effects: Vec<PendingEffect>,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            if *self.fail_run_update.lock().expect("poison") {
                return Err(AssistantStoreError::Storage(
                    "forced run update failure".into(),
                ));
            }
            if *self.fail_event_insert.lock().expect("poison") {
                return Err(AssistantStoreError::Storage(
                    "forced event insert failure".into(),
                ));
            }
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let next = match g.runs.get(&state.run_id) {
                Some((ver, _, sk, actor, _)) if sk == scope_key && actor == actor_user_id => {
                    if *ver != expected_version {
                        return Err(AssistantStoreError::VersionConflict {
                            expected: expected_version,
                            actual: *ver,
                        });
                    }
                    ver.saturating_add(1)
                }
                Some(_) => return Err(AssistantStoreError::Forbidden),
                None => return Err(AssistantStoreError::NotFound),
            };
            let mut stored = state.clone();
            stored.store_version = next;
            let mut new_events = Vec::with_capacity(events.len());
            for kind in events {
                let seq = *g.seqs.entry(state.run_id.clone()).or_insert(2);
                g.seqs
                    .insert(state.run_id.clone(), seq.saturating_add(1));
                new_events.push(AssistantRunEvent {
                    run_id: state.run_id.clone(),
                    tenant: tenant.clone(),
                    scope_key: scope_key.to_string(),
                    actor_user_id: actor_user_id.to_string(),
                    conversation_id: state.conversation_id.clone(),
                    seq,
                    kind,
                    at_unix: now_unix(),
                });
            }
            g.runs.insert(
                state.run_id.clone(),
                (
                    next,
                    stored,
                    scope_key.to_string(),
                    actor_user_id.to_string(),
                    tenant.clone(),
                ),
            );
            g.controls.entry(state.run_id.clone()).or_insert((
                scope_key.to_string(),
                actor_user_id.to_string(),
                false,
            ));
            for event in new_events {
                g.events.insert((event.run_id.clone(), event.seq), event);
            }
            for effect in effects {
                g.effect_order.push(effect.effect_id.clone());
                g.effects.insert(effect.effect_id.clone(), effect);
            }
            Ok(next)
        })
    }

    fn save_run_state<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        tenant: &'a TenantScope,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            if *self.fail_run_update.lock().expect("poison") {
                return Err(AssistantStoreError::Storage(
                    "forced run update failure".into(),
                ));
            }
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            if g.tombstones.contains_key(&state.run_id) {
                return Err(AssistantStoreError::Storage(format!(
                    "tombstoned: restore blocked for run {}",
                    state.run_id
                )));
            }
            let next = match g.runs.get(&state.run_id) {
                None => {
                    if expected_version.is_some_and(|v| v != 0) {
                        return Err(AssistantStoreError::VersionConflict {
                            expected: expected_version.unwrap_or(0),
                            actual: 0,
                        });
                    }
                    1
                }
                Some((ver, _, sk, actor, _)) => {
                    if sk != scope_key || actor != actor_user_id {
                        return Err(AssistantStoreError::Forbidden);
                    }
                    if expected_version.is_some_and(|e| e != *ver) {
                        return Err(AssistantStoreError::VersionConflict {
                            expected: expected_version.unwrap_or(0),
                            actual: *ver,
                        });
                    }
                    ver.saturating_add(1)
                }
            };
            g.runs.insert(
                state.run_id.clone(),
                (
                    next,
                    state.clone(),
                    scope_key.to_string(),
                    actor_user_id.to_string(),
                    tenant.clone(),
                ),
            );
            g.run_updated_at
                .insert(state.run_id.clone(), now_unix());
            g.controls.entry(state.run_id.clone()).or_insert((
                scope_key.to_string(),
                actor_user_id.to_string(),
                false,
            ));
            Ok(next)
        })
    }

    fn load_run_state<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<(u64, AgentRunState)>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            match g.runs.get(run_id) {
                Some((ver, state, sk, actor, _)) if sk == scope_key && actor == actor_user_id => {
                    Ok(Some((*ver, state.clone())))
                }
                Some(_) => Err(AssistantStoreError::Forbidden),
                None => Ok(None),
            }
        })
    }

    fn retain_terminal<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
        keep_audit_refs: bool,
    ) -> AssistantStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let (status_label, sk, actor, conversation_id) = match g.runs.get(run_id) {
                Some((_, state, sk, actor, _)) => (
                    format!("{:?}", state.status).to_ascii_lowercase(),
                    sk.clone(),
                    actor.clone(),
                    state.conversation_id.clone(),
                ),
                None => {
                    if g.tombstones.contains_key(run_id) {
                        return Ok(());
                    }
                    return Err(AssistantStoreError::NotFound);
                }
            };
            if sk != scope_key || actor != actor_user_id {
                return Err(AssistantStoreError::Forbidden);
            }
            if keep_audit_refs {
                g.audit_refs.insert(
                    run_id.to_string(),
                    serde_json::json!({
                        "run_id": run_id,
                        "status": status_label,
                    }),
                );
            }
            g.events.retain(|(rid, _), _| rid != run_id);
            g.messages
                .retain(|(_, _, _, _), msg| msg.run_id.as_deref() != Some(run_id));
            g.leases.remove(run_id);
            g.controls.remove(run_id);
            if let Some(entry) = g.runs.get_mut(run_id) {
                entry.1.messages.clear();
                entry.1.tool_execution_ledger.records.clear();
            }
            g.tombstones.insert(
                run_id.to_string(),
                (sk, actor, conversation_id, status_label),
            );
            Ok(())
        })
    }

    fn list_due_terminal<'a>(
        &'a self,
        cutoff_unix: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantResolvedRun>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let mut out = Vec::new();
            for (run_id, (ver, state, sk, actor, tenant)) in g.runs.iter() {
                if g.tombstones.contains_key(run_id) {
                    continue;
                }
                if !matches!(
                    state.status,
                    forge_agent::AgentRunStatus::Done
                        | forge_agent::AgentRunStatus::Cancelled
                        | forge_agent::AgentRunStatus::Failed
                        | forge_agent::AgentRunStatus::OutcomeUnknown
                ) {
                    continue;
                }
                let touched = g.run_updated_at.get(run_id).copied().unwrap_or(0);
                if touched >= cutoff_unix {
                    continue;
                }
                out.push((
                    *ver,
                    state.clone(),
                    sk.clone(),
                    actor.clone(),
                    tenant.clone(),
                ));
                if out.len() >= limit {
                    break;
                }
            }
            Ok(out)
        })
    }

    fn lookup_turn_dedupe<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        conversation_id: &'a str,
        client_turn_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<String>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = (
                scope_key.to_string(),
                actor_user_id.to_string(),
                conversation_id.to_string(),
                client_turn_id.to_string(),
            );
            Ok(g.turn_dedupe.get(&key).cloned())
        })
    }

    fn record_turn_dedupe<'a>(
        &'a self,
        scope_key: &'a str,
        actor_user_id: &'a str,
        conversation_id: &'a str,
        client_turn_id: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<String>> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let key = (
                scope_key.to_string(),
                actor_user_id.to_string(),
                conversation_id.to_string(),
                client_turn_id.to_string(),
            );
            match g.turn_dedupe.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    let existing = e.get().clone();
                    if existing == run_id {
                        Ok(None)
                    } else {
                        Ok(Some(existing))
                    }
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(run_id.to_string());
                    Ok(None)
                }
            }
        })
    }

    fn has_tombstone<'a>(&'a self, run_id: &'a str) -> AssistantStoreFuture<'a, bool> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            Ok(g.tombstones.contains_key(run_id))
        })
    }

    fn resolve_run<'a>(
        &'a self,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<(u64, AgentRunState, String, String, TenantScope)>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            Ok(g.runs.get(run_id).cloned())
        })
    }

    fn list_expired_leases<'a>(
        &'a self,
        now_unix: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<RunLease>> {
        Box::pin(async move {
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let mut out: Vec<_> = g
                .leases
                .values()
                .filter(|l| l.expires_at_unix <= now_unix)
                .cloned()
                .collect();
            out.truncate(limit);
            Ok(out)
        })
    }

    fn list_resumable_runs<'a>(
        &'a self,
        now_unix: u64,
        stale_after_secs: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<String>> {
        Box::pin(async move {
            let _ = stale_after_secs; // memory has no updated_at; lease absence is enough
            let g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let mut out = Vec::new();
            for (run_id, (_ver, state, _, _, _)) in g.runs.iter() {
                let resumable = matches!(
                    state.status,
                    AgentRunStatus::AwaitingModel
                        | AgentRunStatus::AwaitingTools
                        | AgentRunStatus::Running
                );
                if !resumable {
                    continue;
                }
                let live_lease = g
                    .leases
                    .get(run_id)
                    .is_some_and(|l| l.expires_at_unix > now_unix);
                if live_lease {
                    continue;
                }
                out.push(run_id.clone());
                if out.len() >= limit {
                    break;
                }
            }
            Ok(out)
        })
    }

    fn mark_inflight_effects_unknown<'a>(
        &'a self,
        _older_than_unix: u64,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| AssistantStoreError::Storage("poison".into()))?;
            let mut n = 0u64;
            for effect in g.effects.values_mut() {
                if effect.status == EffectStatus::InFlight {
                    effect.status = EffectStatus::Unknown;
                    n = n.saturating_add(1);
                }
            }
            Ok(n)
        })
    }

    fn mark_inflight_attempts_interrupted<'a>(
        &'a self,
        _older_than_unix: u64,
    ) -> AssistantStoreFuture<'a, u64> {
        Box::pin(async move {
            // Memory store has no separate attempt table; driver state owns attempts.
            Ok(0)
        })
    }
}
