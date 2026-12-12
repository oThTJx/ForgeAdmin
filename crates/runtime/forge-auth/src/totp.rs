//! TOTP MFA with encrypted secrets and single-use recovery codes.

use crate::error::{AuthError, AuthResult};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use std::sync::Arc;
use thiserror::Error;
use totp_rs::{Algorithm, Secret, TOTP};

const TOTP_DIGITS: usize = 6;
const TOTP_STEP: u64 = 30;
const TOTP_SKEW: i64 = 1;
const AES_NONCE_LEN: usize = 12;
pub const RECOVERY_CODE_COUNT: usize = 8;
const RECOVERY_CODE_BYTES: usize = 5;

type HmacSha256 = Hmac<Sha256>;

/// Encrypts MFA material at rest.
pub trait SecretCipher: Send + Sync {
    fn encrypt(&self, plaintext: &[u8]) -> AuthResult<Vec<u8>>;
    fn decrypt(&self, ciphertext: &[u8]) -> AuthResult<Vec<u8>>;
}

/// AES-256-GCM cipher. Ciphertext layout: `nonce || ciphertext+tag`.
#[derive(Clone)]
pub struct AesGcmSecretCipher {
    key: [u8; 32],
}

impl AesGcmSecretCipher {
    pub fn new(key: &[u8]) -> AuthResult<Self> {
        if key.len() != 32 {
            return Err(AuthError::Message(
                "AesGcmSecretCipher requires a 32-byte key".into(),
            ));
        }
        let mut buf = [0u8; 32];
        buf.copy_from_slice(key);
        Ok(Self { key: buf })
    }
}

impl SecretCipher for AesGcmSecretCipher {
    fn encrypt(&self, plaintext: &[u8]) -> AuthResult<Vec<u8>> {
        let cipher =
            Aes256Gcm::new_from_slice(&self.key).map_err(|e| AuthError::Message(e.to_string()))?;
        let mut nonce_bytes = [0u8; AES_NONCE_LEN];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from(nonce_bytes);
        let mut out = nonce_bytes.to_vec();
        let ct = cipher
            .encrypt(&nonce, plaintext)
            .map_err(|e| AuthError::Message(e.to_string()))?;
        out.extend_from_slice(&ct);
        Ok(out)
    }

    fn decrypt(&self, ciphertext: &[u8]) -> AuthResult<Vec<u8>> {
        if ciphertext.len() <= AES_NONCE_LEN {
            return Err(AuthError::Message("ciphertext too short".into()));
        }
        let (nonce_bytes, ct) = ciphertext.split_at(AES_NONCE_LEN);
        let cipher =
            Aes256Gcm::new_from_slice(&self.key).map_err(|e| AuthError::Message(e.to_string()))?;
        let nonce_bytes: [u8; AES_NONCE_LEN] = nonce_bytes
            .try_into()
            .map_err(|_| AuthError::Message("invalid nonce length".into()))?;
        let nonce = Nonce::from(nonce_bytes);
        cipher
            .decrypt(&nonce, ct)
            .map_err(|_| AuthError::Message("secret decrypt failed".into()))
    }
}

/// Encrypted TOTP shared secret (never store plaintext).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotpSecret {
    pub ciphertext: Vec<u8>,
}

/// Persisted MFA state for one account.
#[derive(Debug, Clone)]
pub struct TotpAccount {
    pub secret: TotpSecret,
    pub last_timestep: Option<u64>,
    /// Keyed hashes of unused recovery codes.
    pub recovery_hashes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TotpEnrollment {
    pub secret: TotpSecret,
    pub account: TotpAccount,
    pub otpauth_uri: String,
    /// Show once; only hashes remain on [`TotpAccount`].
    pub recovery_codes: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TotpError {
    #[error("invalid totp code")]
    InvalidCode,
    #[error("totp code replayed")]
    Replay,
    #[error("invalid recovery code")]
    InvalidRecoveryCode,
    #[error("{0}")]
    Message(String),
}

impl From<TotpError> for AuthError {
    fn from(value: TotpError) -> Self {
        match value {
            TotpError::InvalidCode | TotpError::InvalidRecoveryCode => {
                AuthError::InvalidCredentials
            }
            TotpError::Replay => AuthError::Unauthorized("totp replay"),
            TotpError::Message(m) => AuthError::Message(m),
        }
    }
}

#[derive(Clone)]
pub struct TotpVerifier {
    cipher: Arc<dyn SecretCipher>,
    issuer: String,
    now_unix: Arc<dyn Fn() -> u64 + Send + Sync>,
    recovery_pepper: Vec<u8>,
}

impl TotpVerifier {
    pub fn new(cipher: Arc<dyn SecretCipher>) -> Self {
        Self {
            cipher,
            issuer: "Forge".into(),
            now_unix: Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            }),
            recovery_pepper: b"forge-totp-recovery".to_vec(),
        }
    }

    pub fn with_issuer(mut self, issuer: impl Into<String>) -> Self {
        self.issuer = issuer.into();
        self
    }

    pub fn with_clock<F>(mut self, clock: F) -> Self
    where
        F: Fn() -> u64 + Send + Sync + 'static,
    {
        self.now_unix = Arc::new(clock);
        self
    }

    pub fn with_recovery_pepper(mut self, pepper: impl AsRef<[u8]>) -> Self {
        self.recovery_pepper = pepper.as_ref().to_vec();
        self
    }

    pub fn enroll(&self, account_name: &str) -> Result<TotpEnrollment, TotpError> {
        let mut raw = [0u8; 20];
        OsRng.fill_bytes(&mut raw);
        let ciphertext = self
            .cipher
            .encrypt(&raw)
            .map_err(|e| TotpError::Message(e.to_string()))?;
        let secret = TotpSecret { ciphertext };

        let totp = self
            .totp_from_raw(&raw, account_name)
            .map_err(TotpError::Message)?;
        let otpauth_uri = totp.get_url();

        let mut recovery_codes = Vec::with_capacity(RECOVERY_CODE_COUNT);
        let mut recovery_hashes = Vec::with_capacity(RECOVERY_CODE_COUNT);
        for _ in 0..RECOVERY_CODE_COUNT {
            let code = random_recovery_code();
            recovery_hashes.push(hash_recovery(&self.recovery_pepper, &code));
            recovery_codes.push(code);
        }

        let account = TotpAccount {
            secret: secret.clone(),
            last_timestep: None,
            recovery_hashes,
        };

        Ok(TotpEnrollment {
            secret,
            account,
            otpauth_uri,
            recovery_codes,
        })
    }

    pub fn verify(&self, account: &mut TotpAccount, code: &str) -> Result<(), TotpError> {
        let raw = self
            .cipher
            .decrypt(&account.secret.ciphertext)
            .map_err(|e| TotpError::Message(e.to_string()))?;
        let now = (self.now_unix)();
        let current_step = now / TOTP_STEP;

        if let Some(last) = account.last_timestep {
            if current_step <= last {
                // Still allow skew window codes only if their step is newer than last.
            }
        }

        let totp = self
            .totp_from_raw(&raw, "verify")
            .map_err(TotpError::Message)?;

        for skew in -TOTP_SKEW..=TOTP_SKEW {
            let step_time = now as i64 + skew * TOTP_STEP as i64;
            if step_time < 0 {
                continue;
            }
            let step_unix = step_time as u64;
            let step = step_unix / TOTP_STEP;
            if account.last_timestep.is_some_and(|last| step <= last) {
                continue;
            }
            let expected = totp.generate(step_unix);
            if constant_time_eq(&expected, code) {
                account.last_timestep = Some(step);
                return Ok(());
            }
        }

        // Distinguish replay of the current valid code after success.
        if account.last_timestep.is_some() {
            for skew in -TOTP_SKEW..=TOTP_SKEW {
                let step_time = now as i64 + skew * TOTP_STEP as i64;
                if step_time < 0 {
                    continue;
                }
                let step_unix = step_time as u64;
                let expected = totp.generate(step_unix);
                if constant_time_eq(&expected, code) {
                    return Err(TotpError::Replay);
                }
            }
        }

        Err(TotpError::InvalidCode)
    }

    pub fn consume_recovery_code(
        &self,
        account: &mut TotpAccount,
        code: &str,
    ) -> Result<(), TotpError> {
        let want = hash_recovery(&self.recovery_pepper, code);
        let Some(idx) = account
            .recovery_hashes
            .iter()
            .position(|h| constant_time_eq(h, &want))
        else {
            return Err(TotpError::InvalidRecoveryCode);
        };
        account.recovery_hashes.remove(idx);
        Ok(())
    }

    pub fn decrypt_secret(&self, secret: &TotpSecret) -> AuthResult<Vec<u8>> {
        self.cipher.decrypt(&secret.ciphertext)
    }

    /// Generate a code for a given unix time (tests / enrollment UX).
    pub fn code_at(&self, secret: &TotpSecret, unix: u64) -> Result<String, TotpError> {
        let raw = self
            .cipher
            .decrypt(&secret.ciphertext)
            .map_err(|e| TotpError::Message(e.to_string()))?;
        let totp = self
            .totp_from_raw(&raw, "code")
            .map_err(TotpError::Message)?;
        Ok(totp.generate(unix))
    }

    fn totp_from_raw(&self, raw: &[u8], account_name: &str) -> Result<TOTP, String> {
        let secret = Secret::Raw(raw.to_vec());
        TOTP::new(
            Algorithm::SHA1,
            TOTP_DIGITS,
            1,
            TOTP_STEP,
            secret.to_bytes().map_err(|e| e.to_string())?,
            Some(self.issuer.clone()),
            account_name.to_string(),
        )
        .map_err(|e| e.to_string())
    }
}

fn random_recovery_code() -> String {
    let mut buf = [0u8; RECOVERY_CODE_BYTES];
    OsRng.fill_bytes(&mut buf);
    // Crockford-ish hex groups: xxxxx-xxxxx
    let hex = hex_encode(&buf);
    format!("{}-{}", &hex[..5], &hex[5..])
}

fn hash_recovery(pepper: &[u8], code: &str) -> String {
    let normalized = code.chars().filter(|c| *c != '-').collect::<String>();
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(pepper).expect("HMAC key length is valid for sha256");
    mac.update(normalized.as_bytes());
    hex_encode(&mac.finalize().into_bytes())
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}
