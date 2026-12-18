//! SAML login runtime (W7-5b): assertion validation plus the shared JIT policy.

use std::sync::Arc;

use forge_auth_saml::{
    SamlAssertionValidator, SamlClaims, SamlError, SamlIdentityProvider,
};
use rsa::pkcs8::DecodePublicKey;
use rsa::RsaPublicKey;

use crate::oidc::{decide_by_identity, OidcLogin, OidcLoginRejection};

#[derive(Debug)]
pub enum SamlLoginError {
    NotConfigured,
    Rejected(OidcLoginRejection),
    Assertion(SamlError),
}

impl SamlLoginError {
    pub fn code(&self) -> String {
        match self {
            Self::NotConfigured => "saml_not_configured".into(),
            Self::Rejected(rejection) => rejection.code().into(),
            Self::Assertion(error) => format!("saml_assertion: {error}"),
        }
    }
}

pub struct SamlEnvConfig {
    pub entity_id: String,
    pub audience: String,
    pub public_key_pem: String,
    pub tenant_id: String,
    pub verified_domain: String,
}

impl SamlEnvConfig {
    pub fn from_env() -> Option<Self> {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        Some(Self {
            entity_id: read("FORGE_SAML_ENTITY_ID")?,
            audience: read("FORGE_SAML_AUDIENCE")?,
            public_key_pem: read("FORGE_SAML_PUBLIC_KEY_PEM")?,
            tenant_id: read("FORGE_SAML_TENANT").unwrap_or_default(),
            verified_domain: read("FORGE_SAML_DOMAIN").unwrap_or_default(),
        })
    }
}

pub struct SamlRuntime {
    validator: SamlAssertionValidator,
    pub tenant_id: String,
    pub verified_domain: String,
}

impl SamlRuntime {
    pub fn new(config: SamlEnvConfig) -> Result<Self, String> {
        let key = RsaPublicKey::from_public_key_pem(&config.public_key_pem)
            .map_err(|error| format!("FORGE_SAML_PUBLIC_KEY_PEM: {error}"))?;
        Ok(Self {
            validator: SamlAssertionValidator::new(SamlIdentityProvider {
                entity_id: config.entity_id,
                audience: config.audience,
                verifying_key: key,
            }),
            tenant_id: config.tenant_id,
            verified_domain: config.verified_domain,
        })
    }

    pub fn from_env() -> Option<Result<Self, String>> {
        SamlEnvConfig::from_env().map(Self::new)
    }

    /// Validate one signed assertion and decide what it may do.
    ///
    /// SAML has no dedicated email claim here: the NameID/subject is used only
    /// when it looks like an address, otherwise the login fails closed.
    pub fn login(
        &self,
        assertion_xml: &str,
        signature: &[u8],
        already_member: bool,
    ) -> Result<OidcLogin, SamlLoginError> {
        let SamlClaims {
            subject, identity, ..
        } = self
            .validator
            .validate(assertion_xml, signature)
            .map_err(SamlLoginError::Assertion)?;
        let email = subject.contains('@').then_some(subject.as_str());
        decide_by_identity(
            &self.tenant_id,
            &self.verified_domain,
            email,
            identity,
            already_member,
        )
        .map_err(SamlLoginError::Rejected)
    }
}

/// Shared SAML runtime slot; `None` keeps the ACS route closed.
#[derive(Clone, Default)]
pub struct SharedSaml(pub Option<Arc<SamlRuntime>>);

#[cfg(test)]
mod tests {
    use super::*;
    use forge_auth_saml::{format_assertion, sign_assertion_rsa};
    use rsa::pkcs1v15::SigningKey;
    use sha2::Sha256;
    use rsa::pkcs8::EncodePublicKey;
    use rsa::traits::PublicKeyParts;
    use rsa::{RsaPrivateKey, RsaPublicKey};

    fn keypair() -> (RsaPrivateKey, RsaPublicKey) {
        let private = RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).unwrap();
        let public = RsaPublicKey::from(&private);
        (private, public)
    }

    fn runtime(public: RsaPublicKey) -> SamlRuntime {
        let pem = public.to_public_key_pem(Default::default()).unwrap();
        SamlRuntime::new(SamlEnvConfig {
            entity_id: "https://idp.example".into(),
            audience: "forge".into(),
            public_key_pem: pem,
            tenant_id: "t1".into(),
            verified_domain: "acme.test".into(),
        })
        .unwrap()
    }

    fn signed(private: &RsaPrivateKey, subject: &str, _now: u64) -> (String, Vec<u8>) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let assertion = format_assertion(
            "id-1",
            "https://idp.example",
            "forge",
            now + 300,
            subject,
        );
        let signing_key = SigningKey::<Sha256>::new(private.clone());
        let signature = sign_assertion_rsa(&signing_key, &assertion).unwrap();
        (assertion, signature)
    }

    #[test]
    fn a_signed_assertion_provisions_an_in_domain_identity() {
        let (private, public) = keypair();
        let runtime = runtime(public);
        let now = 1_700_000_000u64;
        let (assertion, signature) = signed(&private, "ada@acme.test", now);
        let login = runtime.login(&assertion, &signature, false).unwrap();
        assert_eq!(
            login.decision,
            crate::scim::JitDecision::Provision("t1".into())
        );
    }

    #[test]
    fn replay_and_bad_signature_are_rejected() {
        let (private, public) = keypair();
        let runtime = runtime(public);
        let now = 1_700_000_000u64;
        let (assertion, signature) = signed(&private, "ada@acme.test", now);
        runtime.login(&assertion, &signature, false).unwrap();
        // Same assertion id again → replay.
        let replay = runtime.login(&assertion, &signature, false).unwrap_err();
        assert!(format!("{:?}", replay).contains("Replay"));

        let (assertion, mut signature) = signed(&private, "ada@acme.test", now);
        signature[0] ^= 0xff;
        let bad = runtime.login(&assertion, &signature, false).unwrap_err();
        assert!(format!("{:?}", bad).contains("InvalidSignature"));
    }

    #[test]
    fn a_non_email_subject_never_provisions() {
        let (private, public) = keypair();
        let runtime = runtime(public);
        let now = 1_700_000_000u64;
        let (assertion, signature) = signed(&private, "employee-42", now);
        let error = runtime.login(&assertion, &signature, false).unwrap_err();
        assert!(error.code().contains("oidc_email_missing"), "{error:?}");
    }

    #[test]
    fn a_foreign_domain_never_provisions() {
        let (private, public) = keypair();
        let runtime = runtime(public);
        let now = 1_700_000_000u64;
        let (assertion, signature) = signed(&private, "ada@other.test", now);
        let error = runtime.login(&assertion, &signature, false).unwrap_err();
        assert!(error.code().contains("oidc_domain_mismatch"), "{error:?}");
    }

    #[test]
    fn a_malformed_public_key_is_a_configuration_error() {
        let error = match SamlRuntime::new(SamlEnvConfig {
            entity_id: "https://idp.example".into(),
            audience: "forge".into(),
            public_key_pem: "not a pem".into(),
            tenant_id: "t1".into(),
            verified_domain: "acme.test".into(),
        }) {
            Ok(_) => panic!("malformed PEM must fail"),
            Err(error) => error,
        };
        assert!(error.contains("FORGE_SAML_PUBLIC_KEY_PEM"), "{error}");
    }
}
