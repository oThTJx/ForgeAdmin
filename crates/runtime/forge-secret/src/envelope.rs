//! AEAD secret envelope with a rotation window (W8-2b).
//!
//! Layout: `"FSB1"` magic, 4-byte big-endian key version, 12-byte nonce, then
//! the AES-256-GCM ciphertext. Sealing always uses the current key; opening
//! accepts the current key, or the previous key while its window is open.

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Key, Nonce};

const MAGIC: &[u8; 4] = b"FSB1";
const NONCE_LEN: usize = 12;
const HEADER_LEN: usize = 8; // magic + version

#[derive(Debug, PartialEq, Eq)]
pub enum SecretError {
    DecryptFailed,
    UnknownVersion,
    PreviousKeyExpired,
    Malformed,
}

impl SecretError {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DecryptFailed => "secret_decrypt_failed",
            Self::UnknownVersion => "secret_unknown_version",
            Self::PreviousKeyExpired => "secret_previous_key_expired",
            Self::Malformed => "secret_malformed",
        }
    }
}

/// Current + optional previous key. The previous key is only usable until
/// `valid_until_unix` so rotation cannot silently extend old material forever.
#[derive(Debug, Clone)]
pub struct KeyRing {
    current_version: u32,
    current: [u8; 32],
    previous: Option<(u32, [u8; 32], u64)>,
}

impl KeyRing {
    pub fn new(version: u32, key: [u8; 32]) -> Self {
        Self {
            current_version: version,
            current: key,
            previous: None,
        }
    }

    pub fn rotate(&mut self, version: u32, key: [u8; 32], previous_valid_until_unix: u64) {
        self.previous = Some((self.current_version, self.current, previous_valid_until_unix));
        self.current_version = version;
        self.current = key;
    }

    pub fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&self.current));
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = cipher
            .encrypt(&nonce, plain)
            .map_err(|_| SecretError::DecryptFailed)?;
        let mut out = Vec::with_capacity(HEADER_LEN + NONCE_LEN + ciphertext.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.current_version.to_be_bytes());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    pub fn open(&self, sealed: &[u8], now_unix: u64) -> Result<Vec<u8>, SecretError> {
        if sealed.len() < HEADER_LEN + NONCE_LEN || &sealed[..4] != MAGIC {
            return Err(SecretError::Malformed);
        }
        let mut version_bytes = [0u8; 4];
        version_bytes.copy_from_slice(&sealed[4..8]);
        let version = u32::from_be_bytes(version_bytes);
        let (key, _) = if version == self.current_version {
            (&self.current, ())
        } else if let Some((previous_version, key, valid_until)) = &self.previous {
            if *previous_version != version {
                return Err(SecretError::UnknownVersion);
            }
            if now_unix >= *valid_until {
                return Err(SecretError::PreviousKeyExpired);
            }
            (key, ())
        } else {
            return Err(SecretError::UnknownVersion);
        };
        let nonce_bytes = &sealed[HEADER_LEN..HEADER_LEN + NONCE_LEN];
        let nonce = Nonce::from_slice(nonce_bytes);
        let ciphertext = &sealed[HEADER_LEN + NONCE_LEN..];
        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
        cipher
            .decrypt(nonce, ciphertext)
            .map_err(|_| SecretError::DecryptFailed)
    }
}
