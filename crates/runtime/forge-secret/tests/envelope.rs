//! W8-2b: AEAD envelope with a rotation window.

use forge_secret::envelope::{KeyRing, SecretError};

fn key(byte: u8) -> [u8; 32] {
    [byte; 32]
}

#[test]
fn seal_open_roundtrip_and_tamper_detection() {
    let ring = KeyRing::new(1, key(7));
    let sealed = ring.seal(b"postgres://user:pass").unwrap();
    assert_eq!(ring.open(&sealed, 0).unwrap(), b"postgres://user:pass");

    let mut tampered = sealed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    assert_eq!(ring.open(&tampered, 0), Err(SecretError::DecryptFailed));

    // Errors never contain plaintext.
    let message = format!("{:?}", ring.open(b"garbage", 0));
    assert!(!message.contains("postgres"));
}

#[test]
fn rotation_keeps_the_old_key_until_its_window_ends() {
    let mut ring = KeyRing::new(1, key(1));
    let old = ring.seal(b"old-secret").unwrap();

    ring.rotate(2, key(2), 1_000);
    assert_eq!(ring.open(&old, 999).unwrap(), b"old-secret");
    assert_eq!(ring.open(&old, 1_000), Err(SecretError::PreviousKeyExpired));

    // New material always uses the current version.
    let fresh = ring.seal(b"new-secret").unwrap();
    assert_eq!(ring.open(&fresh, 2_000).unwrap(), b"new-secret");

    // Unknown versions are rejected, never guessed.
    let mut forged = fresh.clone();
    forged[4] = 99;
    assert_eq!(ring.open(&forged, 2_000), Err(SecretError::UnknownVersion));
}

#[test]
fn missing_previous_key_fails_closed() {
    let ring = KeyRing::new(1, key(1));
    let sealed = ring.seal(b"x").unwrap();
    let mut other = KeyRing::new(5, key(5));
    other.rotate(6, key(6), 10);
    assert!(matches!(
        other.open(&sealed, 0),
        Err(SecretError::UnknownVersion)
    ));
}
