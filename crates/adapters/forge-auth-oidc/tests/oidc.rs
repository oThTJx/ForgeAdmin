use forge_auth_oidc::{
    code_challenge_s256, verify_pkce_s256, Audience, IdTokenClaims, OidcError, OidcFlow,
    OidcProviderConfig, TokenClient, TokenExchangeRequest, TokenResponse,
};
use jsonwebtoken::{EncodingKey, Header};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

const SECRET: &[u8] = b"oidc-test-hs256-secret";

fn config() -> OidcProviderConfig {
    OidcProviderConfig {
        issuer: "https://idp.example/".into(),
        client_id: "forge-admin".into(),
        client_secret: Some("client-secret".into()),
        redirect_uri: "https://app.example/callback".into(),
        audience: "forge-admin".into(),
        authorization_endpoint: "https://idp.example/authorize".into(),
        token_endpoint: "https://idp.example/token".into(),
        default_entry: Some("admin".into()),
    }
}

fn flow_at(now: u64) -> OidcFlow {
    OidcFlow::new(config(), jsonwebtoken::DecodingKey::from_secret(SECRET)).with_clock(move || now)
}

struct LocalIdp {
    /// authorization code → (challenge, id_token claims template bits)
    grants: Mutex<HashMap<String, Grant>>,
    encoding_key: EncodingKey,
    issuer: String,
    audience: String,
    now: u64,
}

struct Grant {
    challenge: String,
    subject: String,
    nonce: String,
    email: Option<String>,
    exp: u64,
    iss_override: Option<String>,
    aud_override: Option<String>,
    nonce_override: Option<String>,
}

impl LocalIdp {
    fn new(now: u64) -> Self {
        Self {
            grants: Mutex::new(HashMap::new()),
            encoding_key: EncodingKey::from_secret(SECRET),
            issuer: "https://idp.example/".into(),
            audience: "forge-admin".into(),
            now,
        }
    }

    fn issue_code(&self, challenge: &str, subject: &str, nonce: &str) -> String {
        let code = uuid::Uuid::new_v4().to_string();
        self.grants.lock().unwrap().insert(
            code.clone(),
            Grant {
                challenge: challenge.to_string(),
                subject: subject.into(),
                nonce: nonce.into(),
                email: Some("alice@example.com".into()),
                exp: self.now + 600,
                iss_override: None,
                aud_override: None,
                nonce_override: None,
            },
        );
        code
    }

    fn with_mut_grant<F: FnOnce(&mut Grant)>(&self, code: &str, f: F) {
        let mut g = self.grants.lock().unwrap();
        f(g.get_mut(code).expect("grant"));
    }

    fn sign(&self, claims: &IdTokenClaims) -> String {
        jsonwebtoken::encode(
            &Header::new(jsonwebtoken::Algorithm::HS256),
            claims,
            &self.encoding_key,
        )
        .unwrap()
    }
}

impl TokenClient for LocalIdp {
    fn exchange(&self, req: &TokenExchangeRequest) -> Result<TokenResponse, OidcError> {
        let mut grants = self.grants.lock().unwrap();
        let grant = grants
            .remove(&req.code)
            .ok_or_else(|| OidcError::Message("unknown code".into()))?;
        verify_pkce_s256(&req.code_verifier, &grant.challenge)?;

        let claims = IdTokenClaims {
            iss: grant.iss_override.unwrap_or_else(|| self.issuer.clone()),
            sub: grant.subject,
            aud: Audience::One(grant.aud_override.unwrap_or_else(|| self.audience.clone())),
            exp: grant.exp,
            iat: self.now,
            nonce: grant.nonce_override.unwrap_or(grant.nonce),
            email: grant.email,
        };
        Ok(TokenResponse {
            id_token: Some(self.sign(&claims)),
            access_token: Some("access".into()),
            token_type: Some("Bearer".into()),
            expires_in: Some(3600),
        })
    }
}

fn challenge_from_url(url: &str) -> String {
    url.split('&')
        .find_map(|p| p.strip_prefix("code_challenge="))
        .expect("challenge")
        .to_string()
}

#[test]
fn happy_path_maps_identity() {
    let now = 1_700_000_000u64;
    let flow = flow_at(now);
    let start = flow.authorization_url().unwrap();
    let challenge = challenge_from_url(&start.url);
    assert_eq!(challenge, code_challenge_s256(&start.pending.code_verifier));

    let idp = LocalIdp::new(now);
    let code = idp.issue_code(&challenge, "user-1", &start.pending.nonce);
    let claims = flow
        .exchange_code(&code, &start.pending.state, &idp)
        .unwrap();
    assert_eq!(claims.subject, "user-1");
    assert_eq!(claims.email.as_deref(), Some("alice@example.com"));
    assert_eq!(claims.identity.user_id.as_deref(), Some("user-1"));
    assert_eq!(
        claims.identity.entry.as_ref().map(|e| e.as_str()),
        Some("admin")
    );
}

#[test]
fn rejects_bad_state() {
    let now = 1_700_000_000u64;
    let flow = flow_at(now);
    let start = flow.authorization_url().unwrap();
    let idp = LocalIdp::new(now);
    let challenge = challenge_from_url(&start.url);
    let code = idp.issue_code(&challenge, "u", &start.pending.nonce);
    let err = flow
        .exchange_code(&code, "not-the-state", &idp)
        .unwrap_err();
    assert_eq!(err, OidcError::InvalidState);
}

#[test]
fn rejects_bad_nonce() {
    let now = 1_700_000_000u64;
    let flow = flow_at(now);
    let start = flow.authorization_url().unwrap();
    let idp = LocalIdp::new(now);
    let challenge = challenge_from_url(&start.url);
    let code = idp.issue_code(&challenge, "u", &start.pending.nonce);
    idp.with_mut_grant(&code, |g| g.nonce_override = Some("wrong-nonce".into()));
    let err = flow
        .exchange_code(&code, &start.pending.state, &idp)
        .unwrap_err();
    assert_eq!(err, OidcError::InvalidNonce);
}

#[test]
fn rejects_bad_issuer() {
    let now = 1_700_000_000u64;
    let flow = flow_at(now);
    let start = flow.authorization_url().unwrap();
    let idp = LocalIdp::new(now);
    let challenge = challenge_from_url(&start.url);
    let code = idp.issue_code(&challenge, "u", &start.pending.nonce);
    idp.with_mut_grant(&code, |g| {
        g.iss_override = Some("https://evil.example/".into())
    });
    let err = flow
        .exchange_code(&code, &start.pending.state, &idp)
        .unwrap_err();
    assert_eq!(err, OidcError::InvalidIssuer);
}

#[test]
fn rejects_bad_audience() {
    let now = 1_700_000_000u64;
    let flow = flow_at(now);
    let start = flow.authorization_url().unwrap();
    let idp = LocalIdp::new(now);
    let challenge = challenge_from_url(&start.url);
    let code = idp.issue_code(&challenge, "u", &start.pending.nonce);
    idp.with_mut_grant(&code, |g| g.aud_override = Some("other-client".into()));
    let err = flow
        .exchange_code(&code, &start.pending.state, &idp)
        .unwrap_err();
    assert_eq!(err, OidcError::InvalidAudience);
}

#[test]
fn rejects_expired_token() {
    let now = 1_700_000_000u64;
    let flow = flow_at(now);
    let start = flow.authorization_url().unwrap();
    let idp = LocalIdp::new(now);
    let challenge = challenge_from_url(&start.url);
    let code = idp.issue_code(&challenge, "u", &start.pending.nonce);
    idp.with_mut_grant(&code, |g| g.exp = now - 1);
    let err = flow
        .exchange_code(&code, &start.pending.state, &idp)
        .unwrap_err();
    assert_eq!(err, OidcError::Expired);
}

#[test]
fn rejects_bad_pkce_verifier() {
    let now = 1_700_000_000u64;
    let flow = flow_at(now);
    let start = flow.authorization_url().unwrap();
    let idp = LocalIdp::new(now);
    let challenge = challenge_from_url(&start.url);
    let code = idp.issue_code(&challenge, "u", &start.pending.nonce);

    struct BadVerifier<'a> {
        inner: &'a LocalIdp,
    }
    impl TokenClient for BadVerifier<'_> {
        fn exchange(&self, req: &TokenExchangeRequest) -> Result<TokenResponse, OidcError> {
            let mut bad = req.clone();
            bad.code_verifier = "not-the-verifier".into();
            self.inner.exchange(&bad)
        }
    }

    let err = flow
        .exchange_code(&code, &start.pending.state, &BadVerifier { inner: &idp })
        .unwrap_err();
    assert_eq!(err, OidcError::InvalidPkceVerifier);
}

#[test]
fn rejects_invalid_signature() {
    let now = 1_700_000_000u64;
    let flow = flow_at(now);
    let start = flow.authorization_url().unwrap();
    let challenge = challenge_from_url(&start.url);

    struct EvilIdp {
        challenge: String,
        nonce: String,
        now: u64,
    }
    impl TokenClient for EvilIdp {
        fn exchange(&self, req: &TokenExchangeRequest) -> Result<TokenResponse, OidcError> {
            verify_pkce_s256(&req.code_verifier, &self.challenge)?;
            let claims = IdTokenClaims {
                iss: "https://idp.example/".into(),
                sub: "u".into(),
                aud: Audience::One("forge-admin".into()),
                exp: self.now + 100,
                iat: self.now,
                nonce: self.nonce.clone(),
                email: None,
            };
            let token = jsonwebtoken::encode(
                &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
                &claims,
                &EncodingKey::from_secret(b"wrong-secret"),
            )
            .unwrap();
            Ok(TokenResponse {
                id_token: Some(token),
                access_token: None,
                token_type: None,
                expires_in: None,
            })
        }
    }

    let idp = EvilIdp {
        challenge,
        nonce: start.pending.nonce.clone(),
        now,
    };
    let err = flow
        .exchange_code("any-code", &start.pending.state, &idp)
        .unwrap_err();
    assert_eq!(err, OidcError::InvalidSignature);
}

#[test]
fn pkce_helper_matches_sha256() {
    let verifier = "abc";
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine;
        URL_SAFE_NO_PAD.encode(digest)
    };
    assert_eq!(code_challenge_s256(verifier), challenge);
    assert!(verify_pkce_s256(verifier, &challenge).is_ok());
    assert!(verify_pkce_s256("nope", &challenge).is_err());
}
