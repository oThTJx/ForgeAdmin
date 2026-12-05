//! Customer-facing assistant routes (feature `assistant`).

use forge_assistant::{
    chat, customer_tool_allowlist, require_customer, AssistantRuntime, AssistantSession, ChatInput,
    ChatReply, HandoffLog, SessionId, ToolCall,
};
use forge_web::{Inject, Json, WebError};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// Customer identity extracted by host middleware (not admin cookie).
#[derive(Clone, Debug)]
pub struct CustomerPrincipal {
    pub user_id: String,
    pub identity: forge_kernel::core::Identity,
}

/// DI bundle for customer assistant.
#[derive(Clone)]
pub struct CustomerAssistantGateway {
    pub runtime: Arc<AssistantRuntime>,
    pub profile: forge_assistant::AssistantProfile,
    pub handoffs: Arc<HandoffLog>,
}

#[derive(Debug, Deserialize)]
pub struct CustomerChatBody {
    pub message: String,
    #[serde(default)]
    pub confirmation_token: Option<String>,
    #[serde(default)]
    pub pending_tool: Option<ToolCall>,
    #[serde(default)]
    pub session_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EscalateBody {
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

/// `POST /assistant/chat` — customer session (caller must inject CustomerPrincipal).
pub async fn customer_assistant_chat(
    Inject(principal): Inject<CustomerPrincipal>,
    Inject(gateway): Inject<CustomerAssistantGateway>,
    Json(body): Json<CustomerChatBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    require_customer(&gateway.profile).map_err(WebError::Forbidden)?;
    // Operator-only tools must be absent from the catalog, not merely denied.
    let _allow = customer_tool_allowlist(&gateway.profile);
    let session = AssistantSession {
        id: SessionId(
            body.session_id
                .unwrap_or_else(|| format!("cust:{}", principal.user_id)),
        ),
        principal: principal.identity.clone(),
        profile: gateway.profile.clone(),
    };
    let reply = chat(
        &gateway.runtime,
        &session,
        ChatInput {
            message: body.message,
            confirmation_token: body.confirmation_token,
            pending_tool: body.pending_tool,
        },
    )
    .await
    .map_err(|e| match e {
        forge_assistant::AssistantError::Forbidden => WebError::Forbidden("forbidden".into()),
        forge_assistant::AssistantError::Invalid(m) => WebError::BadRequest(m),
        other => WebError::Internal(other.to_string()),
    })?;
    let body = match reply {
        ChatReply::Message(text) => json!({"kind":"message","text": text}),
        ChatReply::PendingConfirmation { token, tool } => {
            json!({"kind":"pending_confirmation","token": token, "tool": tool})
        }
    };
    Ok(Json(body))
}

/// `POST /assistant/escalate` — write one handoff record.
pub async fn customer_assistant_escalate(
    Inject(principal): Inject<CustomerPrincipal>,
    Inject(gateway): Inject<CustomerAssistantGateway>,
    Json(body): Json<EscalateBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    require_customer(&gateway.profile).map_err(WebError::Forbidden)?;
    let session_id = body
        .session_id
        .unwrap_or_else(|| format!("cust:{}", principal.user_id));
    let row = gateway.handoffs.escalate(
        session_id,
        principal.user_id.clone(),
        gateway.profile.escalation.handoff_queue.clone(),
        body.note.unwrap_or_else(|| "customer escalate".into()),
    );
    Ok(Json(json!({
        "kind": "escalated",
        "reference": format!("{}:{}", row.queue, row.session_id),
        "queue": row.queue,
    })))
}
