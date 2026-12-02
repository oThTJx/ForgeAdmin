use crate::callback::{
    base64url_nopad, OidcClaims, OidcError, OidcResult, TokenClient, TokenExchangeRequest,
};
use jsonwebtoken::DecodingKey;
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Static OIDC provider settings used to build authorize URLs and validate tokens.
#[derive(Debug, Clone)]
pub struct OidcProviderConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub redirect_uri: String,
    /// Expected `aud` claim (usually the client id).
    pub audience: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    /// Default Forge entry applied when mapping claims → [`forge_kernel::core::Identity`].
    pub default_entry: Option<String>,
}

/// Server-side PKCE + CSRF material for one in-flight login.
#[derive(Debug, Clone)]
pub struct PendingAuthorization {
    pub state: String,
    pub nonce: String,
    pub code_verifier: String,
    pub redirect_uri: String,
}

/// Result of [`OidcFlow::authorization_url`].
#[derive(Debug, Clone)]
pub struct AuthorizationStart {
    pub url: String,
    pub pending: PendingAuthorization,
}

/// In-memory OIDC authorization-code + PKCE orchestrator.
#[derive(Clone)]
pub struct OidcFlow {
    config: OidcProviderConfig,
    decoding_key: DecodingKey,
    pending: Arc<Mutex<HashMap<String, PendingAuthorization>>>,
    /// Overrideable clock for expiry tests (unix seconds).
    now_unix: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl OidcFlow {
    pub fn new(config: OidcProviderConfig, decoding_key: DecodingKey) -> Self {
        Self {
            config,
            decoding_key,
            pending: Arc::new(Mutex::new(HashMap::new())),
            now_unix: Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            }),
        }
    }

    pub fn with_clock<F>(mut self, clock: F) -> Self
    where
        F: Fn() -> u64 + Send + Sync + 'static,
    {
        self.now_unix = Arc::new(clock);
        self
    }

    pub fn config(&self) -> &OidcProviderConfig {
        &self.config
    }

    pub fn decoding_key(&self) -> &DecodingKey {
        &self.decoding_key
    }

    pub fn now_unix(&self) -> u64 {
        (self.now_unix)()
    }

    /// Build the authorization redirect and remember state / nonce / verifier.
    pub fn authorization_url(&self) -> OidcResult<AuthorizationStart> {
        let state = Uuid::new_v4().to_string();
        let nonce = Uuid::new_v4().to_string();
        let code_verifier = random_verifier();
        let challenge = code_challenge_s256(&code_verifier);

        let mut url = format!(
            "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}&code_challenge={}&code_challenge_method=S256",
            self.config.authorization_endpoint,
            urlencoding(&self.config.client_id),
            urlencoding(&self.config.redirect_uri),
            urlencoding("openid profile email"),
            urlencoding(&state),
            urlencoding(&nonce),
            urlencoding(&challenge),
        );
        // Keep deterministic query order for tests that parse challenge from the URL.
        let _ = &mut url;

        let pending = PendingAuthorization {
            state: state.clone(),
            nonce,
            code_verifier,
            redirect_uri: self.config.redirect_uri.clone(),
        };
        self.pending
            .lock()
            .expect("poison")
            .insert(state, pending.clone());

        Ok(AuthorizationStart { url, pending })
    }

    pub fn take_pending(&self, state: &str) -> Option<PendingAuthorization> {
        self.pending.lock().expect("poison").remove(state)
    }

    pub fn peek_pending(&self, state: &str) -> Option<PendingAuthorization> {
        self.pending.lock().expect("poison").get(state).cloned()
    }

    /// Exchange `code` + `state` via `token_client`, then validate the id_token.
    pub fn exchange_code(
        &self,
        code: &str,
        state: &str,
        token_client: &dyn TokenClient,
    ) -> OidcResult<OidcClaims> {
        let pending = self.take_pending(state).ok_or(OidcError::InvalidState)?;

        let tokens = token_client.exchange(&TokenExchangeRequest {
            token_endpoint: self.config.token_endpoint.clone(),
            code: code.to_string(),
            redirect_uri: pending.redirect_uri.clone(),
            client_id: self.config.client_id.clone(),
            client_secret: self.config.client_secret.clone(),
            code_verifier: pending.code_verifier.clone(),
        })?;

        crate::callback::validate_token_response(
            &self.config,
            &self.decoding_key,
            &pending,
            &tokens,
            self.now_unix(),
        )
    }
}

pub fn code_challenge_s256(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64url_nopad(&digest)
}

fn random_verifier() -> String {
    // RFC 7636: 43–128 chars from unreserved. 32 bytes → 43 base64url chars.
    let mut buf = [0u8; 32];
    OsRng.fill_bytes(&mut buf);
    base64url_nopad(&buf)
}

fn urlencoding(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_is_s256_base64url() {
        // Known PKCE test vector (RFC 7636 appendix B).
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = code_challenge_s256(verifier);
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }
}
