//! Live payment notify verification (WeChat Pay v3 + Alipay RSA2).

use base64::Engine;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Sign, RsaPublicKey};
use sha2::{Digest, Sha256};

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

/// Alipay RSA2: sorted `k=v&…` (excluding sign/sign_type) signed with alipay public key.
pub fn verify_alipay_rsa2(
    alipay_public_key: &str,
    params: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let signature = params
        .get("sign")
        .ok_or_else(|| "missing sign".to_string())?;
    let mut pairs: Vec<String> = params
        .iter()
        .filter(|(k, v)| {
            *k != "sign" && *k != "sign_type" && !v.is_empty()
        })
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
