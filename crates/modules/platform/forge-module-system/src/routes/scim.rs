//! SCIM 2.0 user provisioning surface (W7-5b).

use super::SharedScimStore;
use crate::scim::ScimUser;
use crate::tenant::require_platform_domain;
use axum::extract::FromRequestParts;
use axum::extract::State;
use axum::http::request::Parts;
use axum::http::HeaderMap;
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScimUserIn {
    pub tenant_id: String,
    pub external_id: String,
    #[serde(default)]
    pub user_name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default = "default_active")]
    pub active: bool,
}

fn default_active() -> bool {
    true
}

/// A session is optional here: SCIM calls may authenticate with a bearer token
/// instead, so a missing session must not short-circuit the endpoint.
pub(super) struct MaybeSession(pub Option<CurrentUser>);

impl<S> FromRequestParts<S> for MaybeSession
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(
            CurrentUser::from_request_parts(parts, state).await.ok(),
        ))
    }
}

/// SCIM bearer tokens stay opt-in: without a configured token the endpoint
/// keeps requiring a platform-admin session.
static SCIM_TOKEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Test-only seam: production resolves the token from `FORGE_SCIM_TOKEN` (see
/// [`token_from_env`]), which keeps the process-global static deterministic for
/// parallel tests.
#[cfg(test)]
fn install_scim_token(token: &str) {
    let _ = SCIM_TOKEN.set(token.to_string());
}

fn configured_token() -> Option<&'static str> {
    if let Some(token) = SCIM_TOKEN.get() {
        return Some(token.as_str());
    }
    None
}

fn token_from_env() -> Option<String> {
    std::env::var("FORGE_SCIM_TOKEN")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Constant-time comparison so a wrong token cannot be timed byte by byte.
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// `true` when the request carries the configured SCIM bearer token.
pub fn bearer_authorized(headers: &HeaderMap, expected: Option<&str>) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    let Some(value) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let Some(token) = value.strip_prefix("Bearer ").map(str::trim) else {
        return false;
    };
    constant_time_eq(token.as_bytes(), expected.as_bytes())
}

/// `POST /admin/scim/Users` — idempotent tenant-scoped provisioning.
///
/// Two callers exist: an admin session (control shell) and an Identity Provider
/// presenting the configured SCIM bearer token.
pub(super) async fn upsert_user(
    session: MaybeSession,
    headers: HeaderMap,
    State(scim): State<SharedScimStore>,
    State(audit): State<SharedAudit>,
    Json(body): Json<ScimUserIn>,
) -> Result<Json<Value>, WebError> {
    let expected = configured_token()
        .map(str::to_string)
        .or_else(token_from_env);
    let bearer = expected.is_some() && bearer_authorized(&headers, expected.as_deref());
    let actor = match (bearer, session.0) {
        (true, _) => "scim:bearer".to_string(),
        (false, Some(user)) => {
            require_platform_domain(&user)?;
            user.user.id.clone()
        }
        (false, None) if expected.is_none() => {
            return Err(WebError::Unauthorized("scim_token_not_configured".into()));
        }
        (false, None) => return Err(WebError::Unauthorized("scim_token_invalid".into())),
    };
    let payload = ScimUser {
        external_id: body.external_id.trim().to_string(),
        user_name: body.user_name.trim().to_string(),
        email: body.email.trim().to_string(),
        active: body.active,
    };
    let outcome = scim
        .scim_apply(&body.tenant_id, &payload)
        .await
        .map_err(WebError::BadRequest)?;
    append_audit(
        &*audit,
        Some(&actor),
        "scim.users",
        Some(&body.tenant_id),
        "scim.user.upsert",
        None,
        Some(json!({
            "external_id": payload.external_id,
            "action": outcome.action,
            "user_id": outcome.user_id,
            "revoke_sessions": outcome.revoke_sessions,
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": {
            "action": outcome.action,
            "userId": outcome.user_id,
            "revokeSessions": outcome.revoke_sessions,
        }
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::SharedScimStore;
    use crate::scim::MemoryScimStore;
    use axum::extract::State;
    use axum::http::{HeaderValue, StatusCode};
    use forge_admin_runtime::MemoryAuditLog;
    use std::sync::Arc;

    fn headers(token: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(token) = token {
            headers.insert(
                axum::http::header::AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
            );
        }
        headers
    }

    fn body() -> ScimUserIn {
        ScimUserIn {
            tenant_id: "t1".into(),
            external_id: "ext-1".into(),
            user_name: "ada".into(),
            email: "ada@acme.test".into(),
            active: true,
        }
    }

    #[test]
    fn bearer_matching_is_exact_and_prefix_aware() {
        assert!(bearer_authorized(&headers(Some("s3cret")), Some("s3cret")));
        assert!(!bearer_authorized(&headers(Some("wrong")), Some("s3cret")));
        // No token configured → never authorized.
        assert!(!bearer_authorized(&headers(Some("s3cret")), None));
        // Missing header → never authorized.
        assert!(!bearer_authorized(&HeaderMap::new(), Some("s3cret")));
        // Basic auth is not accepted.
        let mut basic = HeaderMap::new();
        basic.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_static("Basic czNjcmV0"),
        );
        assert!(!bearer_authorized(&basic, Some("s3cret")));
    }

    #[tokio::test]
    async fn bearer_token_provisions_without_a_session() {
        install_scim_token("scim-token");
        let scim: SharedScimStore = Arc::new(MemoryScimStore::default());
        let audit = MemoryAuditLog::shared();

        let out = upsert_user(
            MaybeSession(None),
            headers(Some("scim-token")),
            State(scim.clone()),
            State(audit.clone() as SharedAudit),
            Json(body()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["action"], "create");
        assert!(out.0["data"]["userId"].is_string());
        let entries = audit.entries();
        assert!(entries.iter().any(|entry| {
            entry.actor_user_id.as_deref() == Some("scim:bearer")
                && entry.action == "scim.user.upsert"
        }));
    }

    #[tokio::test]
    async fn a_wrong_or_missing_token_is_unauthorized() {
        install_scim_token("scim-token");
        let scim: SharedScimStore = Arc::new(MemoryScimStore::default());
        let audit = MemoryAuditLog::shared() as SharedAudit;

        let wrong = upsert_user(
            MaybeSession(None),
            headers(Some("nope")),
            State(scim.clone()),
            State(audit.clone()),
            Json(body()),
        )
        .await
        .unwrap_err();
        assert!(format!("{wrong:?}").contains("scim_token_invalid"));

        let missing = upsert_user(
            MaybeSession(None),
            HeaderMap::new(),
            State(scim),
            State(audit),
            Json(body()),
        )
        .await
        .unwrap_err();
        assert!(format!("{missing:?}").contains("scim_token_invalid"));
        let _ = StatusCode::UNAUTHORIZED;
    }
}
