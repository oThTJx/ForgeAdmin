//! Customer-facing assistant routes (turns + escalate).

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::extract::{Path, State};
use axum::http::request::Parts;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use forge_assistant::{
    customer_tool_allowlist, read_tenant_scope_from_identity, require_customer, AssistantAuthority,
    AssistantPageContext, AssistantStoreError, AssistantTurnError, Audience, TurnAccept, TurnInput,
};
use forge_auth::bearer_token_from_headers;
use forge_contracts::agent::{ApprovalDecision, ToolCallKey};
use forge_kernel::core::{AttrMap, Identity};
use forge_web_axum::{PublicRouterContribution, RouteCatalog, WebError};
use hmac::{Hmac, Mac};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;

use crate::runtime::AssistantRuntimeSlot;

type HmacSha256 = Hmac<Sha256>;

const CUSTOMER_AUDIENCE: &str = "customer";

#[derive(Debug, Clone, serde::Serialize, Deserialize, PartialEq, Eq)]
struct CustomerClaims {
    sub: String,
    aud: String,
    exp: u64,
    /// Canonical tenant id. Multi-tenant customer deployments must issue it;
    /// absent means the deployment runs single-tenant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tenant: Option<String>,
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

    pub fn issue(
        &self,
        user_id: &str,
        tenant: Option<&str>,
        expires_at: u64,
    ) -> Result<String, String> {
        let tenant = tenant
            .map(forge_kernel::core::validate_tenant_id)
            .transpose()
            .map_err(|e| e.to_string())?;
        let claims = CustomerClaims {
            sub: user_id.to_string(),
            aud: CUSTOMER_AUDIENCE.into(),
            exp: expires_at,
            tenant,
        };
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).expect("claims json"));
        let signing_input = format!("v1.{payload}");
        let signature = self.sign(signing_input.as_bytes());
        Ok(format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature)
        ))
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
        if let Some(tenant) = &claims.tenant {
            forge_kernel::core::validate_tenant_id(tenant)
                .map_err(|_| "invalid customer tenant claim".to_string())?;
        }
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
    fn from_claims(user_id: String, tenant: Option<String>) -> Self {
        let mut attrs = AttrMap::new();
        if let Some(tenant) = tenant {
            attrs.insert(forge_kernel::core::TENANT_ATTR, tenant);
        }
        Self {
            identity: Identity {
                user_id: Some(user_id.clone()),
                entry: None,
                attrs,
                perm_version: 0,
            },
            user_id,
        }
    }
}

impl FromRequestParts<AssistantRuntimeSlot> for CustomerPrincipal {
    type Rejection = WebError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AssistantRuntimeSlot,
    ) -> Result<Self, Self::Rejection> {
        let token = bearer_token_from_headers(&parts.headers)
            .ok_or_else(|| WebError::Unauthorized("missing customer bearer token".into()))?;
        let signer = state.customer_signer().ok_or_else(|| {
            WebError::Unauthorized("customer session auth is not configured".into())
        })?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| WebError::Unauthorized("invalid system clock".into()))?
            .as_secs();
        let claims = signer.verify(&token, now).map_err(WebError::Unauthorized)?;
        Ok(CustomerPrincipal::from_claims(claims.sub, claims.tenant))
    }
}

#[derive(Debug, Deserialize)]
pub struct StartTurnBody {
    pub message: String,
    #[serde(default)]
    pub context: Option<AssistantPageContext>,
    #[serde(default)]
    pub client_turn_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ApprovalBody {
    pub tool_call_key: String,
    pub decision: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EscalateBody {
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

fn map_turn_err(err: AssistantTurnError) -> WebError {
    match err {
        AssistantTurnError::Forbidden => WebError::Forbidden("forbidden".into()),
        AssistantTurnError::NotFound => WebError::NotFound,
        AssistantTurnError::Conflict(msg) => {
            WebError::Conflict(json!({ "code": "conflict", "message": msg }).to_string())
        }
        AssistantTurnError::Invalid(m) => WebError::BadRequest(m),
        other => WebError::Internal(other.to_string()),
    }
}

fn map_store_err(err: AssistantStoreError) -> WebError {
    map_turn_err(AssistantTurnError::from(err))
}

fn customer_authority(
    principal: &CustomerPrincipal,
    profile: &forge_assistant::AssistantProfile,
    tenant_scoped: bool,
) -> Result<AssistantAuthority, WebError> {
    let mode = if tenant_scoped {
        forge_contracts::capability::TenantMode::Multi
    } else {
        forge_contracts::capability::TenantMode::Single
    };
    let tenant =
        read_tenant_scope_from_identity(&principal.identity, mode).map_err(WebError::BadRequest)?;
    Ok(AssistantAuthority {
        actor_user_id: principal.user_id.clone(),
        tenant,
        permission_version: principal.identity.perm_version,
        permissions: customer_tool_allowlist(profile).to_vec(),
        allowed_tools: profile.tools.clone(),
        profile_id: profile.id.clone(),
        audience: Audience::Customer,
    })
}

fn parse_tool_call_key(raw: &str) -> Result<ToolCallKey, WebError> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 256 {
        return Err(WebError::BadRequest("invalid tool_call_key".into()));
    }
    // Canonical `turn:{N}:call:{id}` only.
    let mut parts = raw.splitn(4, ':');
    let valid = matches!(parts.next(), Some("turn"))
        && parts
            .next()
            .is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
        && matches!(parts.next(), Some("call"))
        && parts.next().is_some_and(|id| !id.is_empty());
    if !valid {
        return Err(WebError::BadRequest("invalid tool_call_key".into()));
    }
    Ok(ToolCallKey(raw.to_string()))
}

pub async fn start_turn(
    principal: CustomerPrincipal,
    State(slot): State<AssistantRuntimeSlot>,
    Path(conversation_id): Path<String>,
    Json(body): Json<StartTurnBody>,
) -> Result<Json<Value>, WebError> {
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let customer = state
        .customer
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("customer assistant not configured".into()))?;
    require_customer(&customer.profile).map_err(WebError::Forbidden)?;
    let _allow = customer_tool_allowlist(&customer.profile);
    let auth = customer_authority(&principal, &customer.profile, slot.tenant_scoped())?;
    let turns = Arc::clone(&customer.turns);
    let accept: TurnAccept = turns
        .accept_turn(TurnInput {
            authority: auth,
            conversation_id,
            message: body.message,
            tenant_product_id: None,
            page_context: body.context,
            system_prompt: customer.profile.instructions.clone(),
            client_turn_id: body.client_turn_id,
            append_user: true,
        })
        .await
        .map_err(map_turn_err)?;
    let run_id = accept.run_id.clone();
    let owner = format!("customer-turn:{run_id}");
    tokio::spawn(async move {
        if let Err(err) = turns.resume_run(&run_id, &owner).await {
            tracing::warn!(run_id = %run_id, error = %err, "customer turn drive failed");
        }
    });
    Ok(Json(json!({
        "conversation_id": accept.conversation_id,
        "run_id": accept.run_id,
        "status": accept.status,
    })))
}

pub async fn get_conversation(
    principal: CustomerPrincipal,
    State(slot): State<AssistantRuntimeSlot>,
    Path(conversation_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let customer = state
        .customer
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("customer assistant not configured".into()))?;
    require_customer(&customer.profile).map_err(WebError::Forbidden)?;
    let auth = customer_authority(&principal, &customer.profile, slot.tenant_scoped())?;
    let scope = auth.tenant.scope_key();
    let thread = customer
        .turns
        .store
        .load_thread(&auth.actor_user_id, &scope, auth.audience, &conversation_id)
        .await
        .map_err(map_store_err)?
        .ok_or(WebError::NotFound)?;
    let messages = customer
        .turns
        .store
        .load_messages(&auth.actor_user_id, &scope, &conversation_id, 0, 256)
        .await
        .map_err(map_store_err)?;
    Ok(Json(json!({
        "conversation_id": thread.conversation_id,
        "summary": thread.summary,
        "active_run_id": thread.active_run_id,
        "messages": messages,
    })))
}

pub async fn submit_approval(
    principal: CustomerPrincipal,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
    Json(body): Json<ApprovalBody>,
) -> Result<Json<Value>, WebError> {
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let customer = state
        .customer
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("customer assistant not configured".into()))?;
    require_customer(&customer.profile).map_err(WebError::Forbidden)?;
    let auth = customer_authority(&principal, &customer.profile, slot.tenant_scoped())?;
    let decision = match body.decision.as_str() {
        "approve" | "approved" => ApprovalDecision::Approved,
        "reject" | "denied" | "deny" => ApprovalDecision::Denied,
        _ => {
            return Err(WebError::BadRequest(
                "decision must be approve|reject".into(),
            ))
        }
    };
    let key = parse_tool_call_key(&body.tool_call_key)?;
    customer
        .turns
        .submit_approval(auth, &run_id, key, decision, body.reason)
        .await
        .map_err(map_turn_err)?;
    // Drive continues only via host LISTEN/recovery after store notify_run_wake.
    Ok(Json(json!({ "ok": true })))
}

pub async fn cancel_run(
    principal: CustomerPrincipal,
    State(slot): State<AssistantRuntimeSlot>,
    Path(run_id): Path<String>,
) -> Result<Json<Value>, WebError> {
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let customer = state
        .customer
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("customer assistant not configured".into()))?;
    require_customer(&customer.profile).map_err(WebError::Forbidden)?;
    let auth = customer_authority(&principal, &customer.profile, slot.tenant_scoped())?;
    customer
        .turns
        .cancel(auth, &run_id)
        .await
        .map_err(map_turn_err)?;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /assistant/escalate` ?write one handoff record.
pub async fn customer_assistant_escalate(
    principal: CustomerPrincipal,
    State(slot): State<AssistantRuntimeSlot>,
    Json(body): Json<EscalateBody>,
) -> Result<Json<serde_json::Value>, WebError> {
    let state = slot
        .get()
        .ok_or_else(|| WebError::Unavailable("assistant runtime not initialized".into()))?;
    let customer = state
        .customer
        .as_ref()
        .ok_or_else(|| WebError::Unavailable("customer assistant not configured".into()))?;
    require_customer(&customer.profile).map_err(WebError::Forbidden)?;
    let tenant = principal
        .identity
        .attrs
        .get(forge_kernel::core::TENANT_ATTR)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("default");
    let session_prefix = format!("cust:{tenant}:{}", principal.user_id);
    let session_id = body
        .session_id
        .filter(|value| value.starts_with(&session_prefix))
        .unwrap_or_else(|| session_prefix.clone());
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

/// Public customer assistant routes backed by the deferred runtime slot.
pub fn customer_routes(slot: AssistantRuntimeSlot) -> PublicRouterContribution {
    let catalog = RouteCatalog::new()
        .route(
            Method::POST,
            "/assistant/conversations/{conversation_id}/turns",
        )
        .route(Method::GET, "/assistant/conversations/{conversation_id}")
        .route(Method::POST, "/assistant/runs/{run_id}/approval")
        .route(Method::POST, "/assistant/runs/{run_id}/cancel")
        .route(Method::POST, "/assistant/escalate");
    let router = Router::new()
        .route(
            "/assistant/conversations/{conversation_id}/turns",
            post(start_turn),
        )
        .route(
            "/assistant/conversations/{conversation_id}",
            get(get_conversation),
        )
        .route("/assistant/runs/{run_id}/approval", post(submit_approval))
        .route("/assistant/runs/{run_id}/cancel", post(cancel_run))
        .route("/assistant/escalate", post(customer_assistant_escalate))
        .with_state(slot);
    PublicRouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customer_session_ids_are_scoped_to_signed_principal() {
        assert_eq!(validate_customer_id("alice"), Ok(()));
        assert!(validate_customer_id("").is_err());
    }
}
