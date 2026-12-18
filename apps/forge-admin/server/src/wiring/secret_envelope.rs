//! AEAD envelope for platform secrets (W8-2b), opt-in by key material.

use std::sync::Arc;

use forge_secret::envelope::KeyRing;
use forge_secret::{EnvelopeSecretStore, SecretStore};

/// `FORGE_SECRET_ENVELOPE_KEY` is 64 hex characters (32 bytes);
/// `FORGE_SECRET_ENVELOPE_VERSION` defaults to 1.
pub fn key_from_values(
    key_hex: Option<&str>,
    version: Option<&str>,
) -> Option<(u32, [u8; 32])> {
    let raw = key_hex.map(str::trim).filter(|value| !value.is_empty())?;
    if raw.len() != 64 || !raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        tracing::warn!("FORGE_SECRET_ENVELOPE_KEY must be 64 hex characters; ignoring it");
        return None;
    }
    let mut key = [0u8; 32];
    for (index, chunk) in raw.as_bytes().chunks(2).enumerate() {
        let text = std::str::from_utf8(chunk).ok()?;
        key[index] = u8::from_str_radix(text, 16).ok()?;
    }
    let version = version
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(1);
    Some((version, key))
}

pub fn key_from_env() -> Option<(u32, [u8; 32])> {
    let key = std::env::var("FORGE_SECRET_ENVELOPE_KEY").ok();
    let version = std::env::var("FORGE_SECRET_ENVELOPE_VERSION").ok();
    key_from_values(key.as_deref(), version.as_deref())
}

/// Wrap `inner` when a key is configured; otherwise return it untouched so a
/// deployment without key material keeps working exactly as before.
pub fn wrap(inner: Arc<dyn SecretStore>) -> Arc<dyn SecretStore> {
    match key_from_env() {
        Some((version, key)) => {
            tracing::info!(version, "platform secrets sealed with AEAD envelope");
            Arc::new(EnvelopeSecretStore::new(inner, KeyRing::new(version, key)))
        }
        None => inner,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn valid_hex_key_parses_into_32_bytes() {
        let (version, key) = key_from_values(Some(KEY), None).expect("key");
        assert_eq!(version, 1);
        assert_eq!(key[0], 0x00);
        assert_eq!(key[31], 0xff);
    }

    #[test]
    fn version_is_taken_from_configuration() {
        let (version, _) = key_from_values(Some(KEY), Some("7")).expect("key");
        assert_eq!(version, 7);
        // A broken version falls back to 1 rather than failing the whole setup.
        let (version, _) = key_from_values(Some(KEY), Some("nope")).expect("key");
        assert_eq!(version, 1);
    }

    #[test]
    fn missing_or_malformed_keys_disable_the_envelope() {
        assert!(key_from_values(None, None).is_none());
        assert!(key_from_values(Some("   "), None).is_none());
        assert!(key_from_values(Some("abcd"), None).is_none());
        let mut not_hex = KEY.to_string();
        not_hex.replace_range(0..1, "z");
        assert!(key_from_values(Some(&not_hex), None).is_none());
    }
}
