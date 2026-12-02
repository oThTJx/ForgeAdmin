use forge_auth::{unix_now, InvitationError, InvitationService};

fn service() -> InvitationService {
    InvitationService::new(b"invite-pepper")
}

#[test]
fn accept_binds_target_identity_and_is_single_use() {
    let svc = service();
    let issued = svc
        .issue("alice@example.com", Some("user-alice".into()), None)
        .unwrap();
    assert!(!issued.plaintext.is_empty());
    assert_ne!(issued.plaintext, issued.token.id);

    let accepted = svc.accept(&issued.plaintext, "alice@example.com").unwrap();
    assert_eq!(accepted.email, "alice@example.com");
    assert_eq!(accepted.user_id.as_deref(), Some("user-alice"));

    let reuse = svc
        .accept(&issued.plaintext, "alice@example.com")
        .unwrap_err();
    assert!(matches!(
        reuse,
        InvitationError::AlreadyUsed | InvitationError::InvalidToken
    ));
}

#[test]
fn expired_invitation_is_rejected() {
    let svc = service();
    let past = unix_now().saturating_sub(60);
    let issued = svc.issue("bob@example.com", None, Some(past)).unwrap();
    let err = svc
        .accept(&issued.plaintext, "bob@example.com")
        .unwrap_err();
    assert!(matches!(err, InvitationError::Expired));
}

#[test]
fn revocation_blocks_accept() {
    let svc = service();
    let issued = svc.issue("carol@example.com", None, None).unwrap();
    svc.revoke(&issued.token.id).unwrap();
    let err = svc
        .accept(&issued.plaintext, "carol@example.com")
        .unwrap_err();
    assert!(matches!(err, InvitationError::Revoked));
}

#[test]
fn wrong_email_is_rejected_and_secret_not_stored() {
    let svc = service();
    let issued = svc.issue("dave@example.com", None, None).unwrap();
    let stored = svc.inspect(&issued.token.id).unwrap();
    assert!(!format!("{stored:?}").contains(&issued.plaintext));
    assert!(!stored.token_hash.is_empty());

    let err = svc
        .accept(&issued.plaintext, "other@example.com")
        .unwrap_err();
    assert!(matches!(err, InvitationError::IdentityMismatch));
}
