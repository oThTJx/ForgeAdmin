//! HMAC-signed API-proxy upload tokens.

use forge_contracts::storage::{now_unix_ms, ObjectStoreError, ObjectStoreResult};
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenClaims {
    pub intent_id: String,
    pub object_key: String,
    pub content_type: String,
    pub max_bytes: u64,
    pub policy_digest: String,
    pub expires_at_unix_ms: u64,
}

pub fn sign_upload_token(
    key: &[u8],
    intent_id: &str,
    object_key: &str,
    content_type: &str,
    max_bytes: u64,
    policy_digest: &str,
    expires_at_unix_ms: u64,
) -> String {
    let payload = format!(
        "up|{intent_id}|{object_key}|{content_type}|{max_bytes}|{policy_digest}|{expires_at_unix_ms}"
    );
    encode(key, &payload)
}

pub fn verify_upload_token(key: &[u8], token: &str) -> ObjectStoreResult<TokenClaims> {
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, token)
        .map_err(|_| ObjectStoreError::Invalid("bad token encoding".into()))?;
    let text =
        String::from_utf8(bytes).map_err(|_| ObjectStoreError::Invalid("bad token utf8".into()))?;
    let (payload, signature) = text
        .rsplit_once('|')
        .ok_or_else(|| ObjectStoreError::Invalid("bad token shape".into()))?;
    let signature = hex::decode(signature)
        .map_err(|_| ObjectStoreError::Invalid("bad token signature encoding".into()))?;
    let mut mac = HmacSha256::new_from_slice(key)
        .map_err(|_| ObjectStoreError::Invalid("invalid token key".into()))?;
    mac.update(payload.as_bytes());
    mac.verify_slice(&signature)
        .map_err(|_| ObjectStoreError::Forbidden("bad token signature".into()))?;

    let parts: Vec<_> = payload.split('|').collect();
    let ["up", intent_id, object_key, content_type, max_bytes, policy_digest, expires] =
        parts.as_slice()
    else {
        return Err(ObjectStoreError::Invalid("unknown token kind".into()));
    };
    let max_bytes = max_bytes
        .parse()
        .map_err(|_| ObjectStoreError::Invalid("bad max_bytes".into()))?;
    let expires_at_unix_ms = expires
        .parse()
        .map_err(|_| ObjectStoreError::Invalid("bad expiry".into()))?;
    if now_unix_ms() > expires_at_unix_ms {
        return Err(ObjectStoreError::Expired);
    }
    Ok(TokenClaims {
        intent_id: (*intent_id).to_string(),
        object_key: (*object_key).to_string(),
        content_type: (*content_type).to_string(),
        max_bytes,
        policy_digest: (*policy_digest).to_string(),
        expires_at_unix_ms,
    })
}

fn encode(key: &[u8], payload: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("hmac key");
    mac.update(payload.as_bytes());
    let raw = format!("{payload}|{}", hex::encode(mac.finalize().into_bytes()));
    base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw)
}
