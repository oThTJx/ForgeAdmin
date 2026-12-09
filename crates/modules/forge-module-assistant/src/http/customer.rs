//! Customer-facing assistant routes.

use axum::extract::FromRequestParts;
use axum::extract::State;
use axum::http::request::Parts;
use axum::routing::post;
use axum::{Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use forge_assistant::{
    chat, customer_tool_allowlist, require_customer, AssistantSession, ChatInput, ChatReply,
    SessionId, ToolCall,
};
use forge_kernel::core::{AttrMap, Identity};
use forge_web_axum::{PublicRouterContribution, RouteCatalog, WebError};
use hmac::{Hmac, Mac};
use http::{HeaderMap, Method};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;

use crate::runtime::AssistantRuntimeSlot;

type HmacSha256 = Hmac<Sha256>;

/// Secret used to verify customer session bearer tokens.
pub const CUSTOMER_SESSION_SECRET_ENV: &str = "FORGE_CUSTOMER_SESSION_SECRET";
const CUSTOMER_AUDIENCE: &str = "customer";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct CustomerClaims {
    sub: String,
    aud: String,
    exp: u64,
}

/// HMAC signer/verifier for customer-owned systems that issue customer sessions.
#[derive(Clone)]
pub struct CustomerSessionSigner {
    secret: Vec<u8>,
}

impl CustomerSessionSigner {
    pub fn new(secret: &str) -> Result<Self, String> {
        if secret.len() < 32 {
            return Err("customer session secret must be at least 32 bytes".into());
        }
        Ok(Self {
            secret: secret.as_bytes().to_vec(),
        })
    }

    pub fn issue(&self, user_id: &str, expires_at: u64) -> String {
        let claims = CustomerClaims {
            sub: user_id.to_string(),
            aud: CUSTOMER_AUDIENCE.into(),
            exp: expires_at,
        };
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).expect("claims json"));
        let signing_input = format!("v1.{payload}");
        let signature = self.sign(signing_input.as_bytes());
        format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    fn verify(&self, token: &str, now: u64) -> Result<CustomerClaims, String> {
        let mut parts = token.split('.');
        let version = parts.next().unwrap_or_default();
        let payload = parts.next().unwrap_or_default();
        let signature = parts.next().unwrap_or_default();
        if version != "v1" || payload.is_empty() || signature.is_empty() || parts.next().is_some() {
            return Err("invalid customer token format".into());
        }
        let signature = URL_SAFE_NO_PAD
            .decode(signature)
            .map_err(|_| "invalid customer token signature encoding".to_string())?;
        let signing_input = format!("{version}.{payload}");
        let mut mac = HmacSha256::new_from_slice(&self.secret)
            .map_err(|_| "invalid customer session secret".to_string())?;
        mac.update(signing_input.as_bytes());
        mac.verify_slice(&signature)
            .map_err(|_| "invalid customer token signature".to_string())?;

        let raw = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| "invalid customer token payload encoding".to_string())?;
        let claims: CustomerClaims = serde_json::from_slice(&raw)
            .map_err(|_| "invalid customer token payload".to_string())?;
        if claims.aud != CUSTOMER_AUDIENCE {
            return Err("invalid customer token audience".into());
        }
        if claims.exp <= now {
            return Err("customer token expired".into());
        }
        validate_customer_id(&claims.sub)?;
        Ok(claims)
    }

    fn sign(&self, value: &[u8]) -> Vec<u8> {
        let mut mac = HmacSha256::new_from_slice(&self.secret).expect("validated secret");
        mac.update(value);
        mac.finalize().into_bytes().to_vec()
    }
}

fn validate_customer_id(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 128 || value.chars().any(|c| c.is_control()) {
        return Err("invalid customer id".into());
    }
    Ok(())
}

/// Customer identity extracted per request (not a process-wide anonymous singleton).
#[derive(Clone, Debug)]
pub struct CustomerPrincipal {
    pub user_id: String,
    pub identity: Identity,
}

impl CustomerPrincipal {
    pub fn from_user_id(user_id: impl Into<String>) -> Self {
        let user_id = user_id.into();
        Self {
            identity: Identity {
                user_id: Some(user_id.clone()),
                entry: None,
                attrs: AttrMap::new(),
                perm_version: 0,
            },
            user_id,
        }
    }
}

impl<S> FromRequestParts<S> for CustomerPrincipal
where
    S: Send + Sync,
{
    type Rejection = WebError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let headers = HeaderMap::from_request_parts(parts, _state)
            .await
            .map_err(|_| WebError::Unauthorized("missing headers".into()))?;
        let authorization = headers
            .get(http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(|| WebError::Unauthorized("missing customer bearer token".into()))?;
        let secret = std::env::var(CUSTOMER_SESSION_SECRET_ENV).map_err(|_| {
            WebError::Unauthorized("customer session auth is not configured".into())
        })?;
        let signer = CustomerSessionSigner::new(&secret)
            .map_err(|_| WebError::Unauthorized("customer session auth is misconfigured".into()))?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| WebError::Unauthorized("invalid system clock".into()))?
            .as_secs();
        let claims = signer
            .verify(authorization, now)
            .map_err(WebError::Unauthorized)?;
        Ok(CustomerPrincipal::from_user_id(claims.sub))
    }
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

/// `POST /assistant/chat` — requires a signed customer bearer token.
pub async fn customer_assistant_chat(
    principal: CustomerPrincipal,
    State(slot): State<AssistantRuntimeSlot>,
    Json(body): Json<CustomerChatBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    let state = slot.get().ok_or_else(|| {
        WebError::Unavailable("assistant runtime not initialized".into())
    })?;
    let customer = state
        .customer
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("customer assistant not configured".into()))?;
    require_customer(&customer.profile).map_err(WebError::Forbidden)?;
    // Operator-only tools must be absent from the catalog, not merely denied.
    let _allow = customer_tool_allowlist(&customer.profile);
    let session_id = customer_scoped_session_id(&principal.user_id, body.session_id)
        .map_err(WebError::BadRequest)?;
    let session = AssistantSession {
        id: SessionId(session_id),
        principal: principal.identity.clone(),
        permissions: Vec::new(),
        profile: customer.profile.clone(),
    };
    let reply = chat(
        &customer.runtime,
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
        ChatReply::PendingConfirmation {
            token,
            pending_tool,
        } => {
            json!({"kind":"pending_confirmation","token": token, "pending_tool": pending_tool})
        }
    };
    Ok(Json(body))
}

/// `POST /assistant/escalate` — write one handoff record.
pub async fn customer_assistant_escalate(
    principal: CustomerPrincipal,
    State(slot): State<AssistantRuntimeSlot>,
    Json(body): Json<EscalateBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    let state = slot.get().ok_or_else(|| {
        WebError::Unavailable("assistant runtime not initialized".into())
    })?;
    let customer = state
        .customer
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("customer assistant not configured".into()))?;
    require_customer(&customer.profile).map_err(WebError::Forbidden)?;
    let session_id = body
        .session_id
        .unwrap_or_else(|| format!("cust:{}", principal.user_id));
    let row = customer.handoffs.escalate(
        session_id,
        principal.user_id.clone(),
        customer.profile.escalation.handoff_queue.clone(),
        body.note.unwrap_or_else(|| "customer escalate".into()),
    );
    Ok(Json(json!({
        "kind": "escalated",
        "reference": format!("{}:{}", row.queue, row.session_id),
        "queue": row.queue,
    })))
}

fn customer_scoped_session_id(
    customer_id: &str,
    requested: Option<String>,
) -> Result<String, String> {
    let label = requested.unwrap_or_else(|| "default".into());
    if label.is_empty() || label.len() > 128 || label.chars().any(|c| c.is_control()) {
        return Err("invalid customer assistant session id".into());
    }
    Ok(format!("cust:{customer_id}:{label}"))
}

/// Public customer assistant routes backed by the deferred runtime slot.
pub fn customer_routes(slot: AssistantRuntimeSlot) -> PublicRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::POST, "/assistant/chat")
        .route(Method::POST, "/assistant/escalate");
    let router = Router::new()
        .route("/assistant/chat", post(customer_assistant_chat))
        .route("/assistant/escalate", post(customer_assistant_escalate))
        .with_state(slot);
    PublicRouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customer_session_ids_are_scoped_to_signed_principal() {
        let alice =
            customer_scoped_session_id("alice", Some("shared".into())).expect("alice session");
        let bob = customer_scoped_session_id("bob", Some("shared".into())).expect("bob session");
        assert_ne!(alice, bob);
        assert_eq!(alice, "cust:alice:shared");
        assert_eq!(bob, "cust:bob:shared");
    }
}
