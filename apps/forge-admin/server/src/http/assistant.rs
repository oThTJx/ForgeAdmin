//! `POST /admin/assistant/chat` — operator/customer assistant (feature `assistant`).

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use forge_assistant::{
    chat, AssistantRuntime, AssistantSession, ChatInput, ChatReply, SessionId, ToolCall,
};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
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
    Message {
        text: String,
    },
    PendingConfirmation {
        token: String,
        pending_tool: ToolCall,
    },
}

/// Session-authenticated assistant chat. Feature-gated; requires `[ai]` + `assistant`.
pub async fn assistant_chat(
    user: CurrentUser,
    State(gateway): State<AssistantGateway>,
    Json(body): Json<ChatRequestBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    if !permissions_grant(
        user.user.permissions.iter().map(String::as_str),
        crate::wiring::assistant_contrib::PERMISSION_CHAT,
    ) {
        return Err(WebError::Forbidden("assistant.chat required".into()));
    }
    let session_id = scoped_session_id(user.user.id.as_str(), body.session_id, &user.session_id)
        .map_err(WebError::BadRequest)?;
    let session = AssistantSession {
        id: SessionId(session_id),
        principal: user.identity.clone(),
        permissions: user.user.permissions.clone(),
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
        ChatReply::PendingConfirmation {
            token,
            pending_tool,
        } => ChatResponseBody::PendingConfirmation {
            token,
            pending_tool,
        },
    };
    Ok(Json(json!(body)))
}

fn scoped_session_id(
    user_id: &str,
    requested: Option<String>,
    fallback: &str,
) -> Result<String, String> {
    let label = requested.unwrap_or_else(|| fallback.to_string());
    if label.is_empty() || label.len() > 128 || label.chars().any(|c| c.is_control()) {
        return Err("invalid assistant session id".into());
    }
    Ok(format!("{user_id}:{label}"))
}

/// Protected operator assistant routes (state already applied).
pub fn protected_routes(gateway: AssistantGateway) -> RouterContribution {
    let catalog = RouteCatalog::new().route(Method::POST, "/admin/assistant/chat");
    let router = Router::new()
        .route("/admin/assistant/chat", post(assistant_chat))
        .with_state(gateway);
    RouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_session_ids_are_scoped_by_authenticated_user() {
        let alice =
            scoped_session_id("alice", Some("shared".into()), "alice-session").expect("alice");
        let bob = scoped_session_id("bob", Some("shared".into()), "bob-session").expect("bob");
        assert_ne!(alice, bob);
        assert_eq!(alice, "alice:shared");
        assert_eq!(bob, "bob:shared");
    }
}
