//! AEAD envelope for platform secrets (W8-2b), opt-in by key material.

use std::sync::Arc;

use forge_secret::envelope::KeyRing;
use forge_secret::{EnvelopeSecretStore, SecretStore};

/// `FORGE_SECRET_ENVELOPE_KEY` is 64 hex characters (32 bytes);
/// `FORGE_SECRET_ENVELOPE_VERSION` defaults to 1.
pub fn key_from_values(key_hex: Option<&str>, version: Option<&str>) -> Option<KeyRing> {
    let raw = key_hex.map(str::trim).filter(|value| !value.is_empty())?;
    KeyRing::from_hex(raw, version)
}

pub fn key_from_env() -> Option<KeyRing> {
    KeyRing::from_hex_env()
}

/// Wrap `inner` when a key is configured; otherwise return it untouched so a
/// deployment without key material keeps working exactly as before.
pub fn wrap(inner: Arc<dyn SecretStore>) -> Arc<dyn SecretStore> {
    match key_from_env() {
        Some(ring) => {
            tracing::info!("platform secrets sealed with AEAD envelope");
            Arc::new(EnvelopeSecretStore::new(inner, ring))
        }
        None => inner,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn sealed_secrets_roundtrip_through_the_configured_ring() {
        let ring = key_from_values(Some(KEY), Some("7")).expect("key");
        let sealed = ring.seal(b"hello").expect("seal");
        assert_eq!(ring.open(&sealed, 0).expect("open"), b"hello");
    }

    #[test]
    fn malformed_keys_disable_the_envelope() {
        assert!(key_from_values(None, None).is_none());
        assert!(key_from_values(Some("   "), None).is_none());
        assert!(key_from_values(Some("abcd"), None).is_none());
        let mut not_hex = KEY.to_string();
        not_hex.replace_range(0..1, "z");
        assert!(key_from_values(Some(&not_hex), None).is_none());
    }
}
