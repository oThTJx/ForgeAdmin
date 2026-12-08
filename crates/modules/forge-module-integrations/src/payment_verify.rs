//! Live payment notify verification (WeChat Pay v3 + Alipay RSA2).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Sign, RsaPublicKey};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Normalized settlement notice after provider-specific parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementNotice {
    pub out_trade_no: String,
    pub amount_cents: u64,
    pub trade_state: String,
}

#[cfg_attr(not(test), allow(dead_code))]
fn parse_public_key(pem_or_raw: &str) -> Result<RsaPublicKey, String> {
    let trimmed = pem_or_raw.trim();
    if trimmed.contains("BEGIN") {
        RsaPublicKey::from_public_key_pem(trimmed)
            .or_else(|_| RsaPublicKey::from_pkcs1_pem(trimmed))
            .map_err(|e| format!("public key pem: {e}"))
    } else {
        // Alipay often stores base64 body without PEM headers.
        let mut pem = String::from("-----BEGIN PUBLIC KEY-----\n");
        for chunk in trimmed.as_bytes().chunks(64) {
            pem.push_str(&String::from_utf8_lossy(chunk));
            pem.push('\n');
        }
        pem.push_str("-----END PUBLIC KEY-----");
        RsaPublicKey::from_public_key_pem(&pem)
            .or_else(|_| {
                let mut pem1 = String::from("-----BEGIN RSA PUBLIC KEY-----\n");
                for chunk in trimmed.as_bytes().chunks(64) {
                    pem1.push_str(&String::from_utf8_lossy(chunk));
                    pem1.push('\n');
                }
                pem1.push_str("-----END RSA PUBLIC KEY-----");
                RsaPublicKey::from_pkcs1_pem(&pem1)
            })
            .map_err(|e| format!("public key raw: {e}"))
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn verify_sha256_rsa(public_pem: &str, message: &[u8], signature_b64: &str) -> Result<(), String> {
    let key = parse_public_key(public_pem)?;
    let sig = base64::engine::general_purpose::STANDARD
        .decode(signature_b64.trim())
        .map_err(|e| format!("signature base64: {e}"))?;
    let digest = Sha256::digest(message);
    key.verify(Pkcs1v15Sign::new::<Sha256>(), &digest, &sig)
        .map_err(|e| format!("rsa verify failed: {e}"))
}

/// WeChat Pay v3: `timestamp\nnonce\nbody\n` signed with platform cert.
#[cfg_attr(not(test), allow(dead_code))]
pub fn verify_wechat_pay_v3(
    platform_public_key_pem: &str,
    timestamp: &str,
    nonce: &str,
    body: &[u8],
    signature_b64: &str,
) -> Result<(), String> {
    let mut message = Vec::with_capacity(timestamp.len() + nonce.len() + body.len() + 4);
    message.extend_from_slice(timestamp.as_bytes());
    message.push(b'\n');
    message.extend_from_slice(nonce.as_bytes());
    message.push(b'\n');
    message.extend_from_slice(body);
    message.push(b'\n');
    verify_sha256_rsa(platform_public_key_pem, &message, signature_b64)
}

/// Decrypt WeChat Pay v3 `resource` (AEAD_AES_256_GCM).
pub fn decrypt_wechat_resource(
    api_v3_key: &str,
    associated_data: &str,
    nonce: &str,
    ciphertext_b64: &str,
) -> Result<Vec<u8>, String> {
    let key_bytes = api_v3_key.as_bytes();
    if key_bytes.len() != 32 {
        return Err(format!(
            "wechat api_v3_key must be 32 bytes, got {}",
            key_bytes.len()
        ));
    }
    let cipher = Aes256Gcm::new_from_slice(key_bytes).map_err(|e| format!("aes key: {e}"))?;
    let nonce_bytes = nonce.as_bytes();
    if nonce_bytes.len() != 12 {
        return Err(format!(
            "wechat resource nonce must be 12 bytes, got {}",
            nonce_bytes.len()
        ));
    }
    let nonce = Nonce::from(
        <[u8; 12]>::try_from(nonce_bytes)
            .map_err(|_| "wechat resource nonce must be exactly 12 bytes".to_string())?,
    );
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(ciphertext_b64.trim())
        .map_err(|e| format!("resource ciphertext base64: {e}"))?;
    // aes-gcm expects ciphertext || tag; WeChat packs them together in ciphertext.
    cipher
        .decrypt(
            &nonce,
            aes_gcm::aead::Payload {
                msg: &ciphertext,
                aad: associated_data.as_bytes(),
            },
        )
        .map_err(|_| "wechat resource decrypt failed (invalid ciphertext or key)".into())
}

/// Parse decrypted WeChat transaction resource into a settlement notice.
pub fn parse_wechat_settlement(resource: &Value) -> Result<SettlementNotice, String> {
    let trade_state = resource
        .get("trade_state")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "wechat resource missing trade_state".to_string())?;
    if trade_state != "SUCCESS" {
        return Err(format!("wechat trade_state not SUCCESS: {trade_state}"));
    }
    let out_trade_no = resource
        .get("out_trade_no")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "wechat resource missing out_trade_no".to_string())?
        .to_string();
    let amount_cents = resource
        .pointer("/amount/total")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            resource
                .pointer("/amount/total")
                .and_then(|v| v.as_i64())
                .map(|v| v.max(0) as u64)
        })
        .ok_or_else(|| "wechat resource missing amount.total".to_string())?;
    if amount_cents == 0 {
        return Err("wechat amount.total must be > 0".into());
    }
    Ok(SettlementNotice {
        out_trade_no,
        amount_cents,
        trade_state: trade_state.into(),
    })
}

/// Alipay notify params → settlement (success states only).
pub fn parse_alipay_settlement(
    params: &BTreeMap<String, String>,
) -> Result<SettlementNotice, String> {
    let trade_status = params
        .get("trade_status")
        .map(String::as_str)
        .ok_or_else(|| "alipay missing trade_status".to_string())?;
    if !matches!(trade_status, "TRADE_SUCCESS" | "TRADE_FINISHED") {
        return Err(format!("alipay trade_status not success: {trade_status}"));
    }
    let out_trade_no = params
        .get("out_trade_no")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "alipay missing out_trade_no".to_string())?;
    let amount_raw = params
        .get("total_amount")
        .or_else(|| params.get("receipt_amount"))
        .ok_or_else(|| "alipay missing total_amount".to_string())?;
    let amount_cents = parse_yuan_to_cents(amount_raw)?;
    if amount_cents == 0 {
        return Err("alipay total_amount must be > 0".into());
    }
    Ok(SettlementNotice {
        out_trade_no,
        amount_cents,
        trade_state: trade_status.into(),
    })
}

fn parse_yuan_to_cents(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    if let Ok(cents) = trimmed.parse::<u64>() {
        // Integer yuan without decimals → treat as yuan only when containing '.' elsewhere.
        if !trimmed.contains('.') {
            return Ok(cents.saturating_mul(100));
        }
    }
    let parts: Vec<_> = trimmed.split('.').collect();
    if parts.len() > 2 {
        return Err(format!("invalid amount {raw}"));
    }
    let yuan: u64 = parts[0]
        .parse()
        .map_err(|_| format!("invalid amount yuan {raw}"))?;
    let cents: u64 = match parts.get(1) {
        None => 0,
        Some(frac) => {
            let padded = format!("{:0<2}", &frac[..frac.len().min(2)]);
            padded
                .parse()
                .map_err(|_| format!("invalid amount frac {raw}"))?
        }
    };
    Ok(yuan.saturating_mul(100).saturating_add(cents))
}

/// Optional expected amount check (order / intent).
pub fn assert_amount_match(
    notice: &SettlementNotice,
    expected_cents: Option<u64>,
) -> Result<(), String> {
    if let Some(expected) = expected_cents {
        if notice.amount_cents != expected {
            return Err(format!(
                "amount mismatch: notified {} cents != expected {expected}",
                notice.amount_cents
            ));
        }
    }
    Ok(())
}

/// Alipay RSA2: sorted `k=v&…` (excluding sign/sign_type) signed with alipay public key.
#[cfg_attr(not(test), allow(dead_code))]
pub fn verify_alipay_rsa2(
    alipay_public_key: &str,
    params: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let signature = params
        .get("sign")
        .ok_or_else(|| "missing sign".to_string())?;
    let mut pairs: Vec<String> = params
        .iter()
        .filter(|(k, v)| *k != "sign" && *k != "sign_type" && !v.is_empty())
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    pairs.sort();
    let content = pairs.join("&");
    verify_sha256_rsa(alipay_public_key, content.as_bytes(), signature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::pkcs8::EncodePublicKey;
    use rsa::{Pkcs1v15Sign, RsaPrivateKey};
    use sha2::Sha256;

    #[test]
    fn roundtrip_wechat_style_message() {
        let mut rng = rsa::rand_core::OsRng;
        let private = RsaPrivateKey::new(&mut rng, 2048).expect("key");
        let public = RsaPublicKey::from(&private);
        let pem = public
            .to_public_key_pem(rsa::pkcs8::LineEnding::LF)
            .expect("pem");
        let body = br#"{"id":"1"}"#;
        let mut message = Vec::new();
        message.extend_from_slice(b"123\n");
        message.extend_from_slice(b"abc\n");
        message.extend_from_slice(body);
        message.push(b'\n');
        let digest = Sha256::digest(&message);
        let sig = private
            .sign(Pkcs1v15Sign::new::<Sha256>(), &digest)
            .expect("sign");
        let b64 = base64::engine::general_purpose::STANDARD.encode(sig);
        verify_wechat_pay_v3(&pem, "123", "abc", body, &b64).expect("ok");
    }

    #[test]
    fn alipay_sorted_content_verifies() {
        let mut rng = rsa::rand_core::OsRng;
        let private = RsaPrivateKey::new(&mut rng, 2048).expect("key");
        let public = RsaPublicKey::from(&private);
        let pem = public
            .to_public_key_pem(rsa::pkcs8::LineEnding::LF)
            .expect("pem");
        let mut params = std::collections::BTreeMap::new();
        params.insert("app_id".into(), "2021".into());
        params.insert("out_trade_no".into(), "T1".into());
        params.insert("sign_type".into(), "RSA2".into());
        let content = "app_id=2021&out_trade_no=T1";
        let digest = Sha256::digest(content.as_bytes());
        let sig = private
            .sign(Pkcs1v15Sign::new::<Sha256>(), &digest)
            .expect("sign");
        params.insert(
            "sign".into(),
            base64::engine::general_purpose::STANDARD.encode(sig),
        );
        verify_alipay_rsa2(&pem, &params).expect("ok");
    }
}
