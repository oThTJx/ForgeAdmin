use forge_auth::{
    unix_now, WebAuthnAssertionRequest, WebAuthnError, WebAuthnService, WebAuthnTestAuthenticator,
};

fn service() -> WebAuthnService {
    WebAuthnService::new("localhost", "http://localhost:5180")
}

#[test]
fn challenge_is_single_use_and_origin_bound() {
    let svc = service();
    let reg = svc.begin_registration("user-1").unwrap();
    assert_eq!(reg.origin, "http://localhost:5180");

    // Wrong origin must fail before crypto.
    let mut auth = WebAuthnTestAuthenticator::new();
    let forged = auth
        .finish_registration(&svc, &reg, "http://evil.example")
        .unwrap_err();
    assert!(matches!(forged, WebAuthnError::OriginMismatch));

    // Correct origin registers once.
    let cred = auth
        .finish_registration(&svc, &reg, "http://localhost:5180")
        .unwrap();
    assert_eq!(cred.user_id, "user-1");
    assert!(!cred.revoked);
    assert_eq!(cred.sign_count, 1);

    // Challenge cannot be reused.
    let reuse = auth
        .finish_registration(&svc, &reg, "http://localhost:5180")
        .unwrap_err();
    assert!(matches!(
        reuse,
        WebAuthnError::ChallengeReuse | WebAuthnError::UnknownChallenge
    ));
}

#[test]
fn counter_regression_is_rejected() {
    let svc = service();
    let reg = svc.begin_registration("user-2").unwrap();
    let mut auth = WebAuthnTestAuthenticator::new();
    let cred = auth
        .finish_registration(&svc, &reg, "http://localhost:5180")
        .unwrap();

    let assert_req = svc.begin_assertion("user-2").unwrap();
    let ok = auth
        .finish_assertion(&svc, &assert_req, &cred.id, 2)
        .unwrap();
    assert_eq!(ok.sign_count, 2);

    let assert_req2 = svc.begin_assertion("user-2").unwrap();
    let err = auth
        .finish_assertion(&svc, &assert_req2, &cred.id, 2)
        .unwrap_err();
    assert!(matches!(err, WebAuthnError::CounterRegression));
}

#[test]
fn revoked_credential_fails_authentication() {
    let svc = service();
    let reg = svc.begin_registration("user-3").unwrap();
    let mut auth = WebAuthnTestAuthenticator::new();
    let cred = auth
        .finish_registration(&svc, &reg, "http://localhost:5180")
        .unwrap();

    svc.revoke_credential(&cred.id).unwrap();

    let assert_req = svc.begin_assertion("user-3").unwrap();
    let err = auth
        .finish_assertion(&svc, &assert_req, &cred.id, 2)
        .unwrap_err();
    assert!(matches!(err, WebAuthnError::Revoked));
}

#[test]
fn assertion_requires_matching_challenge_origin() {
    let svc = service();
    let reg = svc.begin_registration("user-4").unwrap();
    let mut auth = WebAuthnTestAuthenticator::new();
    let cred = auth
        .finish_registration(&svc, &reg, "http://localhost:5180")
        .unwrap();

    let assert_req = WebAuthnAssertionRequest {
        challenge_id: "missing".into(),
        challenge: vec![1, 2, 3],
        origin: "http://localhost:5180".into(),
        rp_id: "localhost".into(),
        allow_credential_ids: vec![cred.id.clone()],
        user_id: "user-4".into(),
        created_at_unix: unix_now(),
    };
    let err = auth
        .finish_assertion(&svc, &assert_req, &cred.id, 2)
        .unwrap_err();
    assert!(matches!(err, WebAuthnError::UnknownChallenge));
}
