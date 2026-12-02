use forge_auth_saml::{
    format_assertion, sign_assertion_rsa, SamlAssertionValidator, SamlError, SamlIdentityProvider,
};
use rsa::pkcs1v15::SigningKey;
use rsa::RsaPrivateKey;
use sha2::Sha256;

fn keys() -> (RsaPrivateKey, SigningKey<Sha256>) {
    let mut rng = rand_core::OsRng;
    let private = RsaPrivateKey::new(&mut rng, 2048).expect("key");
    let signing = SigningKey::<Sha256>::new(private.clone());
    (private, signing)
}

fn validator_at(now: u64, private: &RsaPrivateKey) -> SamlAssertionValidator {
    let idp = SamlIdentityProvider {
        entity_id: "https://idp.example/saml".into(),
        audience: "https://sp.example/saml".into(),
        verifying_key: private.to_public_key(),
    };
    SamlAssertionValidator::new(idp).with_clock(move || now)
}

#[test]
fn accepts_valid_signed_assertion() {
    let now = 1_700_000_000u64;
    let (private, signing) = keys();
    let validator = validator_at(now, &private);
    let xml = format_assertion(
        "assert-1",
        "https://idp.example/saml",
        "https://sp.example/saml",
        now + 600,
        "alice",
    );
    let sig = sign_assertion_rsa(&signing, &xml).unwrap();
    let claims = validator.validate(&xml, &sig).unwrap();
    assert_eq!(claims.subject, "alice");
    assert_eq!(claims.identity.user_id.as_deref(), Some("alice"));
}

#[test]
fn rejects_unsigned_assertion() {
    let now = 1_700_000_000u64;
    let (private, _) = keys();
    let validator = validator_at(now, &private);
    let xml = format_assertion(
        "assert-2",
        "https://idp.example/saml",
        "https://sp.example/saml",
        now + 600,
        "alice",
    );
    let err = validator.validate(&xml, &[]).unwrap_err();
    assert_eq!(err, SamlError::Unsigned);
}

#[test]
fn rejects_bad_signature_issuer_audience_expiry_and_replay() {
    let now = 1_700_000_000u64;
    let (private, signing) = keys();
    let validator = validator_at(now, &private);

    let good = format_assertion(
        "assert-3",
        "https://idp.example/saml",
        "https://sp.example/saml",
        now + 600,
        "alice",
    );
    let good_sig = sign_assertion_rsa(&signing, &good).unwrap();

    // Bad signature (wrong key).
    let (other, other_signing) = keys();
    let _ = other;
    let bad_sig = sign_assertion_rsa(&other_signing, &good).unwrap();
    assert_eq!(
        validator.validate(&good, &bad_sig).unwrap_err(),
        SamlError::InvalidSignature
    );

    // Bad issuer.
    let bad_issuer = format_assertion(
        "assert-4",
        "https://evil.example/saml",
        "https://sp.example/saml",
        now + 600,
        "alice",
    );
    let sig = sign_assertion_rsa(&signing, &bad_issuer).unwrap();
    assert_eq!(
        validator.validate(&bad_issuer, &sig).unwrap_err(),
        SamlError::InvalidIssuer
    );

    // Bad audience.
    let bad_aud = format_assertion(
        "assert-5",
        "https://idp.example/saml",
        "https://other.example/saml",
        now + 600,
        "alice",
    );
    let sig = sign_assertion_rsa(&signing, &bad_aud).unwrap();
    assert_eq!(
        validator.validate(&bad_aud, &sig).unwrap_err(),
        SamlError::InvalidAudience
    );

    // Expired.
    let expired = format_assertion(
        "assert-6",
        "https://idp.example/saml",
        "https://sp.example/saml",
        now - 1,
        "alice",
    );
    let sig = sign_assertion_rsa(&signing, &expired).unwrap();
    assert_eq!(
        validator.validate(&expired, &sig).unwrap_err(),
        SamlError::Expired
    );

    // Replay.
    validator.validate(&good, &good_sig).unwrap();
    assert_eq!(
        validator.validate(&good, &good_sig).unwrap_err(),
        SamlError::Replay
    );
}
