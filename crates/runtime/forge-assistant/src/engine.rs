//! Assistant chat engine with confirmation-gated writes.

use std::sync::Arc;
use std::time::Duration;

use forge_kernel::core::{ActorKind, Identity, ModuleContext};

use crate::confirmation::ConfirmationStore;
use crate::context::{assemble_prompt, ContextBudget};
use crate::model_loop::{ModelLoop, ModelStep};
use crate::profile::AssistantProfile;
use crate::store::{ConversationStore, SessionId, Turn, TurnRole};
use crate::tool_source::{ToolCall, ToolSource, ToolSourceError};

#[derive(Debug, Clone)]
pub struct AssistantSession {
    pub id: SessionId,
    pub principal: Identity,
    pub permissions: Vec<String>,
    pub profile: AssistantProfile,
}

#[derive(Debug, Clone)]
pub struct ChatInput {
    pub message: String,
    pub confirmation_token: Option<String>,
    /// When confirming, the client re-sends the proposed tool call.
    pub pending_tool: Option<ToolCall>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChatReply {
    Message(String),
    PendingConfirmation {
        token: String,
        pending_tool: ToolCall,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum AssistantError {
    #[error("model: {0}")]
    Model(String),
    #[error("forbidden")]
    Forbidden,
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("store: {0}")]
    Store(String),
}

pub struct AssistantRuntime {
    pub model: Arc<dyn ModelLoop>,
    pub sources: Vec<Arc<dyn ToolSource>>,
    pub store: Arc<dyn ConversationStore>,
    pub confirmations: ConfirmationStore,
    pub budget: ContextBudget,
    pub audit: std::sync::Mutex<Vec<AuditRow>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRow {
    pub kind: String,
    pub tool: String,
    pub decision: String,
}

impl AssistantRuntime {
    pub fn new(
        model: Arc<dyn ModelLoop>,
        sources: Vec<Arc<dyn ToolSource>>,
        store: Arc<dyn ConversationStore>,
    ) -> Self {
        Self {
            model,
            sources,
            store,
            confirmations: ConfirmationStore::new(Duration::from_secs(300)),
            budget: ContextBudget::default(),
            audit: std::sync::Mutex::new(Vec::new()),
        }
    }

    pub fn audit_rows(&self) -> Vec<AuditRow> {
        self.audit.lock().expect("poison").clone()
    }

    fn source_allowed(profile: &AssistantProfile, key: &str) -> bool {
        // Empty sources list means no tool sources (least privilege).
        !key.is_empty() && profile.sources.iter().any(|s| s == key)
    }

    fn allowed_tools(&self, profile: &AssistantProfile) -> Vec<String> {
        // Empty tools allowlist means **no tools** (explicit opt-in).
        if profile.tools.is_empty() {
            return Vec::new();
        }
        let mut names = Vec::new();
        for src in &self.sources {
            if !Self::source_allowed(profile, src.source_key()) {
                continue;
            }
            for t in src.tools(profile) {
                if profile.tools.iter().any(|a| a == &t.name) {
                    names.push(t.name);
                }
            }
        }
        names.sort();
        names.dedup();
        names
    }

    fn find_source<'a>(
        &'a self,
        profile: &AssistantProfile,
        tool: &str,
    ) -> Option<&'a Arc<dyn ToolSource>> {
        if profile.tools.is_empty() || !profile.tools.iter().any(|t| t == tool) {
            return None;
        }
        self.sources.iter().find(|s| {
            Self::source_allowed(profile, s.source_key())
                && s.tools(profile).iter().any(|t| t.name == tool)
        })
    }
}

/// Max non-mutating tool hops before forcing a no-tools synthesis turn.
const MAX_TOOL_HOPS: u32 = 3;

pub async fn chat(
    runtime: &AssistantRuntime,
    session: &AssistantSession,
    input: ChatInput,
) -> Result<ChatReply, AssistantError> {
    // Confirmation path: execute mutating tool once, then synthesize a reply.
    if let Some(token) = &input.confirmation_token {
        let call = input.pending_tool.clone().ok_or_else(|| {
            AssistantError::Invalid("pending_tool required with confirmation".into())
        })?;
        runtime
            .confirmations
            .take(token, &session.id.0, &call.name, &call.arguments)
            .map_err(AssistantError::Invalid)?;
        run_tool(runtime, session, call, true).await?;
        return continue_model_loop(runtime, session, 0).await;
    }

    runtime
        .store
        .append(
            &session.id,
            Turn {
                role: TurnRole::User,
                content: input.message.clone(),
            },
        )
        .map_err(|e| AssistantError::Store(e.to_string()))?;

    // Summarize when over escalation max_turns.
    let state = runtime
        .store
        .load(&session.id)
        .map_err(|e| AssistantError::Store(e.to_string()))?
        .unwrap_or_default();
    if state.turns.len() > session.profile.escalation.max_turns as usize {
        runtime
            .store
            .summarize(
                &session.id,
                session.profile.escalation.max_turns as usize / 2,
            )
            .map_err(|e| AssistantError::Store(e.to_string()))?;
    }

    continue_model_loop(runtime, session, 0).await
}

async fn continue_model_loop(
    runtime: &AssistantRuntime,
    session: &AssistantSession,
    mut tool_hops: u32,
) -> Result<ChatReply, AssistantError> {
    loop {
        let state = runtime
            .store
            .load(&session.id)
            .map_err(|e| AssistantError::Store(e.to_string()))?
            .unwrap_or_default();
        let prompt = assemble_prompt(&session.profile, &state, runtime.budget);
        let tools = if tool_hops >= MAX_TOOL_HOPS {
            Vec::new()
        } else {
            runtime.allowed_tools(&session.profile)
        };
        let step = runtime
            .model
            .next(&prompt, &tools)
            .await
            .map_err(AssistantError::Model)?;

        match step {
            ModelStep::Message(text) => {
                runtime
                    .store
                    .append(
                        &session.id,
                        Turn {
                            role: TurnRole::Assistant,
                            content: text.clone(),
                        },
                    )
                    .map_err(|e| AssistantError::Store(e.to_string()))?;
                return Ok(ChatReply::Message(text));
            }
            ModelStep::ToolCalls(calls) => {
                let call = calls
                    .into_iter()
                    .next()
                    .ok_or_else(|| AssistantError::Invalid("empty tool calls".into()))?;
                let src = runtime
                    .find_source(&session.profile, &call.name)
                    .ok_or(AssistantError::Forbidden)?;
                if src.is_mutating(&call.name) {
                    let pending =
                        runtime
                            .confirmations
                            .issue(&session.id.0, &call.name, &call.arguments);
                    runtime.audit.lock().expect("poison").push(AuditRow {
                        kind: "assistant.tool_call".into(),
                        tool: call.name.clone(),
                        decision: "pending_confirmation".into(),
                    });
                    return Ok(ChatReply::PendingConfirmation {
                        token: pending.token,
                        pending_tool: call,
                    });
                }
                run_tool(runtime, session, call, false).await?;
                tool_hops = tool_hops.saturating_add(1);
            }
        }
    }
}

async fn run_tool(
    runtime: &AssistantRuntime,
    session: &AssistantSession,
    call: ToolCall,
    confirmed: bool,
) -> Result<(), AssistantError> {
    let src = runtime
        .find_source(&session.profile, &call.name)
        .ok_or(AssistantError::Forbidden)?;
    let mut identity = session.principal.clone();
    identity.attrs.insert(
        crate::sources::PERMISSIONS_ATTR,
        serde_json::to_string(&session.permissions).unwrap_or_else(|_| "[]".into()),
    );
    identity.attrs.insert(
        crate::sources::AUDIENCE_ATTR,
        session.profile.audience.as_str().to_string(),
    );
    let ctx = ModuleContext {
        identity,
        tenant: None,
        trace_id: session.id.0.clone(),
        actor: ActorKind::Agent,
    };
    let result = src.invoke(ctx, call.clone()).await.map_err(|e| match e {
        ToolSourceError::Denied(_) => AssistantError::Forbidden,
        other => AssistantError::Invalid(other.to_string()),
    })?;
    runtime.audit.lock().expect("poison").push(AuditRow {
        kind: "assistant.tool_call".into(),
        tool: call.name.clone(),
        decision: if confirmed {
            "confirmed".into()
        } else {
            "allow".into()
        },
    });
    let text = result.value.to_string();
    runtime
        .store
        .append(
            &session.id,
            Turn {
                role: TurnRole::Tool,
                content: text,
            },
        )
        .map_err(|e| AssistantError::Store(e.to_string()))?;
    Ok(())
}
