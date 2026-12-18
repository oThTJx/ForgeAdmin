//! `POST /auth/saml/callback` (W7-5b ACS): validate the signed assertion, apply
//! the shared JIT policy and issue the session.

use super::oidc_callback::finish_login;
use super::{
    SecureSessionCookie, SharedCatalog, SharedScimStore, SharedSessions, SharedUsers,
};
use crate::saml::{SamlRuntime, SharedSaml};
use axum::extract::State;
use axum::response::Response;
use axum::Json;
use forge_admin_runtime::SharedAudit;
use forge_web_axum::WebError;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(super) struct SamlResponseIn {
    /// The assertion document, base64-encoded (what an ACS form posts).
    pub assertion_b64: String,
    /// PKCS#1 v1.5 RSA signature over the raw assertion bytes, base64.
    pub signature_b64: String,
}

fn decode(value: &str, field: &'static str) -> Result<Vec<u8>, WebError> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(value.trim().as_bytes())
        .map_err(|_| WebError::BadRequest(format!("saml_{field}_invalid_base64")))
}

pub(super) async fn saml_callback(
    State(saml): State<SharedSaml>,
    State(catalog): State<SharedCatalog>,
    State(sessions): State<SharedSessions>,
    State(users): State<SharedUsers>,
    State(scim): State<SharedScimStore>,
    State(audit): State<SharedAudit>,
    State(cookie): State<SecureSessionCookie>,
    Json(body): Json<SamlResponseIn>,
) -> Result<Response, WebError> {
    let runtime: &SamlRuntime = saml
        .0
        .as_deref()
        .ok_or_else(|| WebError::NotFound)?;
    let assertion = decode(&body.assertion_b64, "assertion")?;
    let signature = decode(&body.signature_b64, "signature")?;
    let assertion = String::from_utf8(assertion)
        .map_err(|_| WebError::BadRequest("saml_assertion_not_utf8".into()))?;
    let email = extract_subject(&assertion).unwrap_or_default();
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
    let login = runtime
        .login(&assertion, &signature, already_member)
        .map_err(|error| WebError::Unauthorized(error.code()))?;
    finish_login(
        &runtime.tenant_id,
        "saml",
        &email,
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

/// The adapter's compact assertion format carries the subject as `Subject="…"`.
fn extract_subject(assertion: &str) -> Option<String> {
    let key = "Subject=\"";
    let start = assertion.find(key)? + key.len();
    let end = assertion[start..].find('"')? + start;
    Some(assertion[start..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{
        active_membership, CatalogStore, MembershipStore, MemoryCatalog, TenantRecord,
        TenantStatus, TenantStore,
    };
    use crate::saml::{SamlEnvConfig, SamlRuntime, SharedSaml};
    use crate::scim::MemoryScimStore;
    use base64::Engine;
    use forge_admin_runtime::MemoryAuditLog;
    use forge_auth::{MemorySessionStore, MemoryUserDirectory};
    use forge_auth_saml::{format_assertion, sign_assertion_rsa};
    use forge_kernel::core::AttrMap;
    use rsa::pkcs1v15::SigningKey;
    use rsa::pkcs8::EncodePublicKey;
    use rsa::{RsaPrivateKey, RsaPublicKey};
    use sha2::Sha256;
    use std::sync::Arc;

    fn keys() -> (RsaPrivateKey, RsaPublicKey) {
        let private = RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).unwrap();
        let public = RsaPublicKey::from(&private);
        (private, public)
    }

    fn runtime(public: RsaPublicKey) -> Arc<SamlRuntime> {
        Arc::new(
            SamlRuntime::new(SamlEnvConfig {
                entity_id: "https://idp.example".into(),
                audience: "forge".into(),
                public_key_pem: public.to_public_key_pem(Default::default()).unwrap(),
                tenant_id: "t1".into(),
                verified_domain: "acme.test".into(),
            })
            .unwrap(),
        )
    }

    fn signed(private: &RsaPrivateKey, subject: &str) -> (String, String) {
        use base64::Engine as _;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let assertion = format_assertion("id-1", "https://idp.example", "forge", now + 300, subject);
        let key = SigningKey::<Sha256>::new(private.clone());
        let signature = sign_assertion_rsa(&key, &assertion).unwrap();
        (
            base64::engine::general_purpose::STANDARD.encode(assertion.as_bytes()),
            base64::engine::general_purpose::STANDARD.encode(signature),
        )
    }

    async fn seeded() -> (SharedCatalog, SharedUsers) {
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
        catalog
            .save_membership(active_membership("ada", "t1", vec![], None))
            .await
            .unwrap();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let mut attrs = AttrMap::new();
        attrs.insert("email", "ada@acme.test");
        attrs.insert("tenant", "t1");
        users
            .save(forge_auth::UserAccount {
                id: "ada".into(),
                username: "ada".into(),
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
        (Arc::new(catalog), users)
    }

    #[tokio::test]
    async fn a_valid_assertion_signs_in_an_existing_member() {
        let (private, public) = keys();
        let (catalog, users) = seeded().await;
        let sessions: SharedSessions = Arc::new(MemorySessionStore::new());
        let audit = MemoryAuditLog::shared();
        let (assertion_b64, signature_b64) = signed(&private, "ada@acme.test");
        let response = saml_callback(
            State(SharedSaml(Some(runtime(public)))),
            State(catalog),
            State(sessions.clone()),
            State(users),
            State(Arc::new(MemoryScimStore::default()) as SharedScimStore),
            State(audit.clone() as SharedAudit),
            State(SecureSessionCookie(false)),
            Json(SamlResponseIn {
                assertion_b64,
                signature_b64,
            }),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), http::StatusCode::OK);
        assert_eq!(sessions.list_sessions().await.unwrap().len(), 1);
        assert!(audit
            .entries()
            .iter()
            .any(|entry| entry.action == "auth.saml.login"));
    }

    #[tokio::test]
    async fn a_missing_runtime_closes_the_acs_route() {
        let (catalog, users) = seeded().await;
        let error = saml_callback(
            State(SharedSaml(None)),
            State(catalog),
            State(Arc::new(MemorySessionStore::new()) as SharedSessions),
            State(users),
            State(Arc::new(MemoryScimStore::default()) as SharedScimStore),
            State(MemoryAuditLog::shared() as SharedAudit),
            State(SecureSessionCookie(false)),
            Json(SamlResponseIn {
                assertion_b64: "AA==".into(),
                signature_b64: "AA==".into(),
            }),
        )
        .await
        .unwrap_err();
        assert!(format!("{error:?}").contains("NotFound"));
    }
}
