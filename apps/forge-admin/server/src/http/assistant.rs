//! `POST /admin/assistant/chat` — operator/customer assistant (feature `assistant`).

use forge_assistant::{
    chat, AssistantRuntime, AssistantSession, ChatInput, ChatReply, SessionId, ToolCall,
};
use forge_auth::CurrentUser;
use forge_web::{Inject, Json, WebError};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// DI handle for the process-local assistant runtime.
#[derive(Clone)]
pub struct AssistantGateway {
    pub runtime: std::sync::Arc<AssistantRuntime>,
    pub profile: forge_assistant::AssistantProfile,
}

#[derive(Debug, Deserialize)]
pub struct ChatRequestBody {
    pub message: String,
    #[serde(default)]
    pub confirmation_token: Option<String>,
    #[serde(default)]
    pub pending_tool: Option<ToolCall>,
    #[serde(default)]
    pub session_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatResponseBody {
    Message { text: String },
    PendingConfirmation { token: String, tool: String },
}

/// Session-authenticated assistant chat. Feature-gated; requires `[ai]` + `assistant`.
pub async fn assistant_chat(
    user: CurrentUser,
    Inject(gateway): Inject<AssistantGateway>,
    Json(body): Json<ChatRequestBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    let session = AssistantSession {
        id: SessionId(
            body.session_id
                .unwrap_or_else(|| user.session_id.clone()),
        ),
        principal: user.identity.clone(),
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
        ChatReply::Message(text) => ChatResponseBody::Message { text },
        ChatReply::PendingConfirmation { token, tool } => {
            ChatResponseBody::PendingConfirmation { token, tool }
        }
    };
    Ok(Json(json!(body)))
}
