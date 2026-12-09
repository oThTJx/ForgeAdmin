//! Shared RFC 8785 JCS hashing for contract fingerprints.
//!
//! All schema/policy/argument digests must use this helper. Crates must not
//! implement independent canonical-JSON variants.

use sha2::{Digest, Sha256};

/// SHA-256 hex digest of RFC 8785 JCS bytes for `value`, prefixed with `sha256:`.
pub fn canonical_json_sha256(value: &serde_json::Value) -> String {
    let bytes = serde_jcs::to_vec(value).expect("RFC 8785 JCS serialize");
    let digest = Sha256::digest(&bytes);
    format!("sha256:{}", hex::encode(digest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn key_order_does_not_change_digest() {
        let a = json!({"z": 1, "a": true});
        let b = json!({"a": true, "z": 1});
        assert_eq!(canonical_json_sha256(&a), canonical_json_sha256(&b));
    }
}
