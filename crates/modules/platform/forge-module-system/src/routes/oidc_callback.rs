//! `GET /auth/oidc/callback` (W7-5b): exchange the code, verify the ID token,
//! apply the JIT policy and issue an admin session.

use super::{SecureSessionCookie, SharedCatalog, SharedScimStore, SharedSessions, SharedUsers};
use crate::oidc::{decide_login, JitDecision, OidcRuntime};
use crate::scim::ScimUser;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{
    new_session_id, set_session_cookie, unix_now, SessionRecord, TenantBinding,
};
use forge_web_axum::WebError;
use http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

const ENTRY: &str = "admin";
const SESSION_TTL_SECS: u64 = 12 * 60 * 60;

/// Optional OIDC runtime, so a deployment without provider settings keeps the
/// route closed instead of failing to boot.
#[derive(Clone, Default)]
pub struct SharedOidc(pub Option<Arc<OidcRuntime>>);

impl axum::extract::FromRef<super::SystemState> for crate::saml::SharedSaml {
    fn from_ref(state: &super::SystemState) -> Self {
        Self(state.saml.clone())
    }
}

impl axum::extract::FromRef<super::SystemState> for SharedOidc {
    fn from_ref(state: &super::SystemState) -> Self {
        Self(state.oidc.clone())
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct CallbackQuery {
    code: String,
    state: String,
}

pub(super) async fn oidc_callback(
    Query(query): Query<CallbackQuery>,
    State(oidc): State<SharedOidc>,
    State(catalog): State<SharedCatalog>,
    State(sessions): State<SharedSessions>,
    State(users): State<SharedUsers>,
    State(scim): State<SharedScimStore>,
    State(audit): State<SharedAudit>,
    State(cookie): State<SecureSessionCookie>,
) -> Result<Response, WebError> {
    let runtime = oidc
        .0
        .ok_or_else(|| WebError::NotFound)?;
    let runtime_exchange = runtime.clone();
    let claims = tokio::task::spawn_blocking(move || {
        runtime_exchange.claims(&query.code, &query.state)
    })
    .await
    .map_err(|error| WebError::Internal(error.to_string()))?
    .map_err(|error| WebError::Unauthorized(format!("{error:?}")))?;

    let email = claims.email.clone().unwrap_or_default();
    let account = users
        .find_by_email(&email)
        .await
        .map_err(WebError::from)?;
    let already_member = match &account {
        Some(account) => catalog
            .get_membership(account.id.clone(), runtime.tenant_id.clone())
            .await
            .map_err(WebError::Internal)?
            .is_some(),
        None => false,
    };
    let login = decide_login(
        &claims,
        &runtime.tenant_id,
        &runtime.verified_domain,
        already_member,
    )
    .map_err(|rejection| WebError::Forbidden(rejection.code().into()))?;

    finish_login(
        &runtime.tenant_id,
        "oidc",
        &claims.subject,
        &email,
        login,
        account,
        &users,
        &sessions,
        &scim,
        &audit,
        cookie,
    )
    .await
}

/// Shared tail of every federated login: provision or resolve the member, issue
/// the session, audit the sign-in.
#[allow(clippy::too_many_arguments)]
pub(super) async fn finish_login(
    tenant_id: &str,
    provider: &str,
    subject: &str,
    email: &str,
    login: crate::oidc::OidcLogin,
    account: Option<forge_auth::UserAccount>,
    users: &SharedUsers,
    sessions: &SharedSessions,
    scim: &SharedScimStore,
    audit: &SharedAudit,
    cookie: SecureSessionCookie,
) -> Result<Response, WebError> {
    let _ = users;
    let user_id = match (&login.decision, account) {
        (JitDecision::Provision(tenant), _) => {
            let outcome = scim
                .scim_apply(
                    tenant,
                    &ScimUser {
                        external_id: subject.to_string(),
                        user_name: email.to_string(),
                        email: email.to_string(),
                        active: true,
                    },
                )
                .await
                .map_err(WebError::BadRequest)?;
            outcome.user_id
        }
        (JitDecision::ExistingMember, Some(account)) => account.id,
        (JitDecision::ExistingMember, None) => {
            return Err(WebError::Unauthorized("federated_member_missing".into()));
        }
        (decision, _) => {
            return Err(WebError::Forbidden(format!("{decision:?}")));
        }
    };

    let now = unix_now();
    let session = SessionRecord::build(
        new_session_id(),
        user_id.clone(),
        Vec::new(),
        0,
        Some(ENTRY.into()),
        now,
        Some(now + SESSION_TTL_SECS),
        TenantBinding::tenant(tenant_id.to_string()),
        None,
    )
    .map_err(WebError::BadRequest)?;
    sessions
        .create(session.clone())
        .await
        .map_err(WebError::from)?;
    append_audit(
        audit.as_ref(),
        Some(&user_id),
        "system.oidc",
        Some(tenant_id),
        format!("auth.{provider}.login").as_str(),
        None,
        Some(json!({
            "email": email,
            "subject": subject,
            "provisioned": matches!(login.decision, JitDecision::Provision(_)),
        })),
    )
    .await?;
    let mut response = (
        StatusCode::OK,
        Json::<Value>(json!({
            "ok": true,
            "user_id": user_id,
            "provisioned": matches!(login.decision, JitDecision::Provision(_)),
        })),
    )
        .into_response();
    response.headers_mut().append(
        http::header::SET_COOKIE,
        set_session_cookie(&session.session_id, SESSION_TTL_SECS, cookie.0),
    );
    Ok(response)
}

#[derive(Debug, Deserialize)]
pub(super) struct StartQuery {
    #[serde(default)]
    pub entry: Option<String>,
}

/// `GET /auth/oidc/start`: bounce the browser to the IdP.
pub(super) async fn oidc_start(
    Query(_query): Query<StartQuery>,
    State(oidc): State<SharedOidc>,
) -> Result<Response, WebError> {
    let runtime = oidc.0.ok_or_else(|| WebError::NotFound)?;
    let start = runtime
        .authorization_start()
        .map_err(|error| WebError::Internal(format!("{error:?}")))?;
    let mut response = axum::response::Redirect::temporary(&start.url).into_response();
    response.headers_mut().append(
        http::header::SET_COOKIE,
        http::HeaderValue::from_str(&format!(
            "forge_oidc_state={}; Path=/auth/oidc; HttpOnly; SameSite=Lax; Max-Age=600",
            start.pending.state
        ))
        .map_err(|error| WebError::Internal(error.to_string()))?,
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{
        active_membership, CatalogStore, MembershipStore, MemoryCatalog, TenantRecord,
        TenantStatus, TenantStore,
    };
    use crate::oidc::{OidcEnvConfig, OidcRuntime};
    use crate::scim::MemoryScimStore;
    use forge_admin_runtime::MemoryAuditLog;
    use forge_auth::MemorySessionStore;
    use forge_auth_oidc::{
        OidcProviderConfig, OidcResult, TokenClient, TokenExchangeRequest, TokenResponse,
    };
    use forge_kernel::core::AttrMap;
    use jsonwebtoken::{encode, EncodingKey, Header};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    const SECRET: &[u8] = b"callback-secret";

    struct FixedTokenClient {
        token: Mutex<String>,
    }

    impl FixedTokenClient {
        fn new() -> Self {
            Self {
                token: Mutex::new(String::new()),
            }
        }
    }

    impl TokenClient for FixedTokenClient {
        fn exchange(&self, _request: &TokenExchangeRequest) -> OidcResult<TokenResponse> {
            Ok(TokenResponse {
                id_token: Some(self.token.lock().unwrap().clone()),
                access_token: None,
                token_type: Some("Bearer".into()),
                expires_in: Some(60),
            })
        }
    }

    fn env_config() -> OidcEnvConfig {
        OidcEnvConfig {
            provider: OidcProviderConfig {
                issuer: "https://idp.example".into(),
                client_id: "client-1".into(),
                client_secret: None,
                redirect_uri: "https://app/auth/oidc/callback".into(),
                audience: "client-1".into(),
                authorization_endpoint: "https://idp.example/authorize".into(),
                token_endpoint: "https://idp.example/token".into(),
                default_entry: Some("admin".into()),
            },
            hs256_secret: SECRET.to_vec(),
            tenant_id: "t1".into(),
            verified_domain: "acme.test".into(),
            token_timeout_secs: 1,
        }
    }

    fn sign(nonce: String, email: &str) -> String {
        encode(
            &Header::default(),
            &json!({
                "iss": "https://idp.example",
                "sub": "sub-1",
                "aud": "client-1",
                "exp": u64::MAX / 2,
                "iat": 1_700_000_000u64,
                "nonce": nonce,
                "email": email,
            }),
            &EncodingKey::from_secret(SECRET),
        )
        .unwrap()
    }

    async fn seeded_catalog() -> SharedCatalog {
        let catalog = MemoryCatalog::new();
        let now = forge_auth::unix_now();
        catalog
            .save_tenant(TenantRecord {
                id: "t1".into(),
                name: "t1".into(),
                status: TenantStatus::Active,
                description: None,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
        Arc::new(catalog)
    }

    async fn account(users: &SharedUsers, id: &str, email: &str) {
        let mut attrs = AttrMap::new();
        attrs.insert("email", email);
        attrs.insert("tenant", "t1");
        users
            .save(forge_auth::UserAccount {
                id: id.into(),
                username: id.into(),
                password: "x".into(),
                status: forge_auth::UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs,
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: false,
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn an_existing_member_gets_a_session_and_an_audit_row() {
        let catalog = seeded_catalog().await;
        catalog
            .save_membership(active_membership("ada", "t1", vec![], None))
            .await
            .unwrap();
        let users: SharedUsers = Arc::new(forge_auth::MemoryUserDirectory::new());
        account(&users, "ada", "ada@acme.test").await;
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());

        let client = Arc::new(FixedTokenClient::new());
        let runtime = Arc::new(OidcRuntime::new(env_config(), client.clone()));
        let start = runtime.authorization_start().unwrap();
        *client.token.lock().unwrap() = sign(start.pending.nonce.clone(), "ada@acme.test");

        let audit = MemoryAuditLog::shared();
        let response = oidc_callback(
            Query(CallbackQuery {
                code: "code-1".into(),
                state: start.pending.state.clone(),
            }),
            State(SharedOidc(Some(runtime))),
            State(catalog.clone()),
            State(sessions.clone()),
            State(users),
            State(Arc::new(MemoryScimStore::default()) as SharedScimStore),
            State(audit.clone() as SharedAudit),
            State(SecureSessionCookie(false)),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(sessions.list_sessions().await.unwrap().len(), 1);
        assert!(audit
            .entries()
            .iter()
            .any(|entry| entry.action == "auth.oidc.login"));
    }

    #[tokio::test]
    async fn a_missing_runtime_closes_the_route() {
        let catalog = seeded_catalog().await;
        let error = oidc_callback(
            Query(CallbackQuery {
                code: "c".into(),
                state: "s".into(),
            }),
            State(SharedOidc(None)),
            State(catalog),
            State(Arc::new(MemorySessionStore::new()) as SharedSessions),
            State(Arc::new(forge_auth::MemoryUserDirectory::new()) as SharedUsers),
            State(Arc::new(MemoryScimStore::default()) as SharedScimStore),
            State(MemoryAuditLog::shared() as SharedAudit),
            State(SecureSessionCookie(false)),
        )
        .await
        .unwrap_err();
        assert!(format!("{error:?}").contains("NotFound"));
    }
}
