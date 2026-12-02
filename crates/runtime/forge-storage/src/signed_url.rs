//! HMAC-signed upload/download tokens for proxy URLs.

use forge_contracts::storage::{now_unix_ms, ObjectStoreError, ObjectStoreResult};
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub fn sign_upload_token(
    key: &[u8],
    object_key: &str,
    content_type: &str,
    max_bytes: u64,
    expires_at_unix_ms: u64,
) -> String {
    let payload = format!("up|{object_key}|{content_type}|{max_bytes}|{expires_at_unix_ms}");
    encode(key, &payload)
}

pub fn sign_download_token(key: &[u8], object_key: &str, expires_at_unix_ms: u64) -> String {
    let payload = format!("dn|{object_key}|{expires_at_unix_ms}");
    encode(key, &payload)
}

pub fn verify_token(key: &[u8], token: &str) -> ObjectStoreResult<TokenClaims> {
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, token)
        .map_err(|_| ObjectStoreError::Invalid("bad token encoding".into()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| ObjectStoreError::Invalid("bad token utf8".into()))?;
    let (payload, sig) = text
        .rsplit_once('|')
        .ok_or_else(|| ObjectStoreError::Invalid("bad token shape".into()))?;
    let expected = hex_mac(key, payload);
    if expected != sig {
        return Err(ObjectStoreError::Forbidden("bad token signature"));
    }
    let parts: Vec<_> = payload.split('|').collect();
    match parts.as_slice() {
        ["up", object_key, content_type, max_bytes, expires] => {
            let expires_at_unix_ms: u64 = expires
                .parse()
                .map_err(|_| ObjectStoreError::Invalid("bad expiry".into()))?;
            if now_unix_ms() > expires_at_unix_ms {
                return Err(ObjectStoreError::Expired);
            }
            Ok(TokenClaims::Upload {
                object_key: object_key.to_string(),
                content_type: content_type.to_string(),
                max_bytes: max_bytes
                    .parse()
                    .map_err(|_| ObjectStoreError::Invalid("bad max_bytes".into()))?,
                expires_at_unix_ms,
            })
        }
        ["dn", object_key, expires] => {
            let expires_at_unix_ms: u64 = expires
                .parse()
                .map_err(|_| ObjectStoreError::Invalid("bad expiry".into()))?;
            if now_unix_ms() > expires_at_unix_ms {
                return Err(ObjectStoreError::Expired);
            }
            Ok(TokenClaims::Download {
                object_key: object_key.to_string(),
                expires_at_unix_ms,
            })
        }
        _ => Err(ObjectStoreError::Invalid("unknown token kind".into())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenClaims {
    Upload {
        object_key: String,
        content_type: String,
        max_bytes: u64,
        expires_at_unix_ms: u64,
    },
    Download {
        object_key: String,
        expires_at_unix_ms: u64,
    },
}

fn encode(key: &[u8], payload: &str) -> String {
    let sig = hex_mac(key, payload);
    let raw = format!("{payload}|{sig}");
    base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw)
}

fn hex_mac(key: &[u8], payload: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("hmac key");
    mac.update(payload.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}
