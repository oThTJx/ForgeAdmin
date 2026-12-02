use forge_auth::{AesGcmSecretCipher, SecretCipher, TotpError, TotpVerifier, RECOVERY_CODE_COUNT};
use std::sync::Arc;

fn verifier() -> TotpVerifier {
    let key = [7u8; 32];
    let cipher: Arc<dyn SecretCipher> = Arc::new(AesGcmSecretCipher::new(&key).unwrap());
    TotpVerifier::new(cipher).with_clock(|| 1_700_000_000)
}

#[test]
fn enroll_encrypts_secret_and_issues_recovery_codes() {
    let v = verifier();
    let enrolled = v.enroll("alice").unwrap();
    assert_eq!(enrolled.recovery_codes.len(), RECOVERY_CODE_COUNT);
    assert!(enrolled.otpauth_uri.contains("otpauth://totp/"));
    assert!(enrolled.otpauth_uri.contains("alice"));

    // Ciphertext must not equal the raw secret bytes.
    let raw = v.decrypt_secret(&enrolled.secret).unwrap();
    assert!(!enrolled.secret.ciphertext.is_empty());
    assert_ne!(enrolled.secret.ciphertext, raw);

    // Recovery codes are not stored in plaintext on the account.
    for code in &enrolled.recovery_codes {
        let dump = format!("{:?}", enrolled.account);
        assert!(!dump.contains(code));
    }
}

#[test]
fn verify_accepts_clock_skew_window() {
    let v = verifier();
    let enrolled = v.enroll("bob").unwrap();
    let code = v.code_at(&enrolled.secret, 1_700_000_000 - 30).unwrap();
    // Current clock is 1_700_000_000; previous step still accepted with skew=1.
    let mut account = enrolled.account;
    v.verify(&mut account, &code).unwrap();
}

#[test]
fn rejects_replay_of_same_timestep() {
    let v = verifier();
    let enrolled = v.enroll("carol").unwrap();
    let code = v.code_at(&enrolled.secret, 1_700_000_000).unwrap();
    let mut account = enrolled.account;
    v.verify(&mut account, &code).unwrap();
    let err = v.verify(&mut account, &code).unwrap_err();
    assert!(matches!(err, TotpError::Replay));
}

#[test]
fn recovery_code_is_single_use() {
    let v = verifier();
    let enrolled = v.enroll("dave").unwrap();
    let code = enrolled.recovery_codes[0].clone();
    let mut account = enrolled.account;
    v.consume_recovery_code(&mut account, &code).unwrap();
    let err = v.consume_recovery_code(&mut account, &code).unwrap_err();
    assert!(matches!(err, TotpError::InvalidRecoveryCode));
}

#[test]
fn wrong_totp_code_fails() {
    let v = verifier();
    let enrolled = v.enroll("erin").unwrap();
    let mut account = enrolled.account;
    let err = v.verify(&mut account, "000000").unwrap_err();
    assert!(matches!(err, TotpError::InvalidCode));
}
