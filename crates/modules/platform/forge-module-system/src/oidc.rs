//! OIDC login runtime (W7-5b): provider config, token exchange and the JIT
//! decision shared with SCIM.

use std::sync::Arc;

use forge_auth_oidc::{
    OidcClaims, OidcError, OidcFlow, OidcProviderConfig, OidcResult, TokenClient,
    TokenExchangeRequest, TokenResponse,
};
use forge_kernel::core::Identity;

use crate::scim::jit_decide;
pub use crate::scim::JitDecision;

/// Verified claims plus what the platform decided for them.
#[derive(Debug, Clone, PartialEq)]
pub struct OidcLogin {
    pub decision: JitDecision,
    pub identity: Identity,
    pub email: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OidcLoginRejection {
    MissingEmail,
    NoTenant,
    DomainMismatch,
}

impl OidcLoginRejection {
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingEmail => "oidc_email_missing",
            Self::NoTenant => "oidc_tenant_missing",
            Self::DomainMismatch => "oidc_domain_mismatch",
        }
    }
}

/// Decide what a verified token may do in its bound tenant.
pub fn decide_login(
    claims: &OidcClaims,
    bound_tenant: &str,
    verified_domain: &str,
    already_member: bool,
) -> Result<OidcLogin, OidcLoginRejection> {
    decide_by_identity(
        bound_tenant,
        verified_domain,
        claims.email.as_deref(),
        claims.identity.clone(),
        already_member,
    )
}

/// Shared JIT policy for every federated identity (OIDC, SAML).
///
/// `email` drives the verified-domain check; a provider that carries no email
/// claim (SAML NameID that is not an address) is rejected rather than trusted.
pub fn decide_by_identity(
    bound_tenant: &str,
    verified_domain: &str,
    email: Option<&str>,
    identity: Identity,
    already_member: bool,
) -> Result<OidcLogin, OidcLoginRejection> {
    let email = email
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(email) = email else {
        return Err(OidcLoginRejection::MissingEmail);
    };
    match jit_decide(bound_tenant, verified_domain, email, already_member) {
        JitDecision::RejectNoTenant => Err(OidcLoginRejection::NoTenant),
        JitDecision::RejectDomain => Err(OidcLoginRejection::DomainMismatch),
        decision => Ok(OidcLogin {
            decision,
            identity,
            email: Some(email.to_string()),
        }),
    }
}

/// Blocks on the token endpoint: the OIDC adapter's `TokenClient` is synchronous,
/// so hosts must call [`OidcRuntime::login`] from a blocking context.
pub struct HttpTokenClient {
    http: reqwest::blocking::Client,
}

impl HttpTokenClient {
    pub fn new(timeout: std::time::Duration) -> Self {
        Self {
            http: reqwest::blocking::Client::builder()
                .timeout(timeout)
                .build()
                .unwrap_or_default(),
        }
    }
}

impl TokenClient for HttpTokenClient {
    fn exchange(&self, request: &TokenExchangeRequest) -> OidcResult<TokenResponse> {
        let mut form = vec![
            ("grant_type", "authorization_code".to_string()),
            ("code", request.code.clone()),
            ("redirect_uri", request.redirect_uri.clone()),
            ("client_id", request.client_id.clone()),
            ("code_verifier", request.code_verifier.clone()),
        ];
        if let Some(secret) = &request.client_secret {
            form.push(("client_secret", secret.clone()));
        }
        let response = self
            .http
            .post(&request.token_endpoint)
            .form(&form)
            .send()
            .map_err(|error| OidcError::Message(error.to_string()))?;
        if !response.status().is_success() {
            return Err(OidcError::Message(format!(
                "token endpoint returned {}",
                response.status().as_u16()
            )));
        }
        response
            .json::<TokenResponse>()
            .map_err(|error| OidcError::Message(error.to_string()))
    }
}

/// Everything the callback route needs for one deployment.
pub struct OidcRuntime {
    flow: OidcFlow,
    client: Arc<dyn TokenClient>,
    pub tenant_id: String,
    pub verified_domain: String,
}

/// Provider settings resolved from the environment; `None` when OIDC is off.
pub struct OidcEnvConfig {
    pub provider: OidcProviderConfig,
    pub hs256_secret: Vec<u8>,
    pub tenant_id: String,
    pub verified_domain: String,
    pub token_timeout_secs: u64,
}

impl OidcEnvConfig {
    pub fn from_env() -> Option<Self> {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let issuer = read("FORGE_OIDC_ISSUER")?;
        let client_id = read("FORGE_OIDC_CLIENT_ID")?;
        let hs256_secret = read("FORGE_OIDC_HS256_SECRET")?;
        let authorization_endpoint = read("FORGE_OIDC_AUTH_ENDPOINT")
            .unwrap_or_else(|| format!("{issuer}/authorize"));
        let token_endpoint =
            read("FORGE_OIDC_TOKEN_ENDPOINT").unwrap_or_else(|| format!("{issuer}/token"));
        let redirect_uri = read("FORGE_OIDC_REDIRECT_URI")
            .unwrap_or_else(|| "/auth/oidc/callback".to_string());
        Some(Self {
            provider: OidcProviderConfig {
                issuer: issuer.clone(),
                client_id: client_id.clone(),
                client_secret: read("FORGE_OIDC_CLIENT_SECRET"),
                redirect_uri,
                audience: client_id,
                authorization_endpoint,
                token_endpoint,
                default_entry: Some("admin".to_string()),
            },
            hs256_secret: hs256_secret.into_bytes(),
            tenant_id: read("FORGE_OIDC_TENANT").unwrap_or_default(),
            verified_domain: read("FORGE_OIDC_DOMAIN").unwrap_or_default(),
            token_timeout_secs: read("FORGE_OIDC_TOKEN_TIMEOUT_SECS")
                .and_then(|value| value.parse().ok())
                .filter(|value: &u64| *value > 0)
                .unwrap_or(10),
        })
    }
}

impl OidcRuntime {
    pub fn new(env: OidcEnvConfig, client: Arc<dyn TokenClient>) -> Self {
        let decoding_key = jsonwebtoken::DecodingKey::from_secret(&env.hs256_secret);
        Self {
            flow: OidcFlow::new(env.provider, decoding_key),
            client,
            tenant_id: env.tenant_id,
            verified_domain: env.verified_domain,
        }
    }

    pub fn from_env() -> Option<Self> {
        let env = OidcEnvConfig::from_env()?;
        let client = Arc::new(HttpTokenClient::new(std::time::Duration::from_secs(
            env.token_timeout_secs,
        )));
        Some(Self::new(env, client))
    }

    /// Exchange the authorization code and verify the ID token.
    pub fn claims(&self, code: &str, state: &str) -> OidcResult<OidcClaims> {
        self.flow.exchange_code(code, state, self.client.as_ref())
    }

    /// Start an authorization: caller stores `pending.state` for CSRF checking.
    pub fn authorization_start(&self) -> OidcResult<forge_auth_oidc::AuthorizationStart> {
        self.flow.authorization_url()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jsonwebtoken::{encode, EncodingKey, Header};
    use serde_json::json;
    use std::sync::Mutex;

    const SECRET: &[u8] = b"oidc-test-secret";

    fn provider() -> OidcProviderConfig {
        OidcProviderConfig {
            issuer: "https://idp.example".into(),
            client_id: "client-1".into(),
            client_secret: Some("s".into()),
            redirect_uri: "https://app/auth/oidc/callback".into(),
            audience: "client-1".into(),
            authorization_endpoint: "https://idp.example/authorize".into(),
            token_endpoint: "https://idp.example/token".into(),
            default_entry: Some("admin".into()),
        }
    }

    struct FakeClient {
        seen: Mutex<Vec<TokenExchangeRequest>>,
        id_token: String,
    }

    impl TokenClient for FakeClient {
        fn exchange(&self, request: &TokenExchangeRequest) -> OidcResult<TokenResponse> {
            self.seen.lock().expect("seen").push(request.clone());
            Ok(TokenResponse {
                access_token: Some("access".into()),
                id_token: Some(self.id_token.clone()),
                token_type: Some("Bearer".into()),
                expires_in: Some(300),
            })
        }
    }

    fn runtime(claims_email: &str) -> (OidcRuntime, Arc<FakeClient>, String) {
        let flow = OidcFlow::new(provider(), jsonwebtoken::DecodingKey::from_secret(SECRET));
        let start = flow.authorization_url().unwrap();
        let token = encode(
            &Header::default(),
            &json!({
                "iss": "https://idp.example",
                "sub": "sub-1",
                "aud": "client-1",
                "exp": u64::MAX / 2,
                "iat": 1_700_000_000u64,
                "nonce": start.pending.nonce,
                "email": claims_email,
            }),
            &EncodingKey::from_secret(SECRET),
        )
        .unwrap();
        let client = Arc::new(FakeClient {
            seen: Mutex::new(Vec::new()),
            id_token: token,
        });
        let runtime = OidcRuntime {
            flow,
            client: client.clone(),
            tenant_id: "t1".into(),
            verified_domain: "acme.test".into(),
        };
        (runtime, client, start.pending.state)
    }

    #[test]
    fn callback_exchanges_the_code_and_decides_provisioning() {
        let (runtime, client, state) = runtime("ada@acme.test");
        let claims = runtime.claims("code-1", &state).expect("claims");
        assert_eq!(claims.subject, "sub-1");
        // The PKCE verifier and redirect URI travel with the exchange.
        let seen = client.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].redirect_uri, "https://app/auth/oidc/callback");
        assert!(!seen[0].code_verifier.is_empty());

        let login =
            decide_login(&claims, &runtime.tenant_id, &runtime.verified_domain, false).unwrap();
        assert_eq!(login.decision, JitDecision::Provision("t1".into()));
        assert_eq!(login.email.as_deref(), Some("ada@acme.test"));
    }

    #[test]
    fn a_replayed_or_unknown_state_is_rejected() {
        let (runtime, _client, state) = runtime("ada@acme.test");
        runtime.claims("code-1", &state).expect("first exchange");
        // State is single-use.
        let error = runtime.claims("code-1", &state).unwrap_err();
        assert!(matches!(error, OidcError::InvalidState), "{error:?}");
        let error = runtime.claims("code-1", "nope").unwrap_err();
        assert!(matches!(error, OidcError::InvalidState), "{error:?}");
    }

    #[test]
    fn a_foreign_domain_never_provisions() {
        let (runtime, _client, state) = runtime("ada@other.test");
        let claims = runtime.claims("code-1", &state).expect("claims");
        assert_eq!(
            decide_login(&claims, &runtime.tenant_id, &runtime.verified_domain, false).unwrap_err(),
            OidcLoginRejection::DomainMismatch
        );
    }

    /// End-to-end over loopback HTTP: a real token endpoint, the blocking
    /// `HttpTokenClient`, and a signed ID token echoing the request's nonce.
    #[tokio::test(flavor = "multi_thread")]
    async fn http_token_client_exchanges_over_the_network() {
        use axum::extract::State;
        use axum::routing::post;
        use axum::{Form, Router};

        #[derive(Clone)]
        struct Signer {
            secret: Vec<u8>,
        }

        async fn token(
            State(signer): State<Signer>,
            Form(form): Form<std::collections::HashMap<String, String>>,
        ) -> axum::Json<serde_json::Value> {
            let nonce = form.get("code").cloned().unwrap_or_default();
            let id_token = encode(
                &Header::default(),
                &json!({
                    "iss": "https://idp.example",
                    "sub": "sub-http",
                    "aud": "client-1",
                    "exp": u64::MAX / 2,
                    "iat": 1_700_000_000u64,
                    "nonce": nonce,
                    "email": "ada@acme.test",
                }),
                &EncodingKey::from_secret(&signer.secret),
            )
            .unwrap();
            axum::Json(json!({
                "id_token": id_token,
                "token_type": "Bearer",
                "expires_in": 300
            }))
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new()
            .route("/token", post(token))
            .with_state(Signer {
                secret: SECRET.to_vec(),
            });
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let mut provider = provider();
        provider.token_endpoint = format!("http://{addr}/token");
        // Both the flow and the blocking client live inside `spawn_blocking`:
        // reqwest::blocking owns a runtime and must not be built on the async
        // runtime. The mock endpoint echoes the form `code` into the token
        // nonce, so the code carries the nonce the flow expects.
        let claims = tokio::task::spawn_blocking(move || {
            let runtime = OidcRuntime::new(
                OidcEnvConfig {
                    provider,
                    hs256_secret: SECRET.to_vec(),
                    tenant_id: "t1".into(),
                    verified_domain: "acme.test".into(),
                    token_timeout_secs: 5,
                },
                Arc::new(HttpTokenClient::new(std::time::Duration::from_secs(5))),
            );
            let start = runtime.authorization_start().unwrap();
            runtime.claims(&start.pending.nonce, &start.pending.state)
        })
        .await
        .unwrap()
        .expect("claims over HTTP");
        assert_eq!(claims.subject, "sub-http");
        assert_eq!(claims.email.as_deref(), Some("ada@acme.test"));
    }
}
