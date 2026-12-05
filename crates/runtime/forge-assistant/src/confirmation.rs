//! Write-tool confirmation tokens (session-bound, TTL).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct PendingConfirmation {
    pub token: String,
    pub session_id: String,
    pub tool: String,
    pub args_hash: String,
    pub expires: Instant,
}

#[derive(Debug, Default)]
pub struct ConfirmationStore {
    inner: Mutex<HashMap<String, PendingConfirmation>>,
    ttl: Duration,
}

impl ConfirmationStore {
    pub fn new(ttl: Duration) -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            ttl,
        }
    }

    pub fn issue(
        &self,
        session_id: &str,
        tool: &str,
        arguments: &serde_json::Value,
    ) -> PendingConfirmation {
        let args_hash = hash_args(arguments);
        let token = format!(
            "cnf_{}",
            &hex::encode(Sha256::digest(
                format!("{session_id}:{tool}:{args_hash}").as_bytes()
            ))[..24]
        );
        let pending = PendingConfirmation {
            token: token.clone(),
            session_id: session_id.to_string(),
            tool: tool.to_string(),
            args_hash,
            expires: Instant::now() + self.ttl,
        };
        self.inner
            .lock()
            .expect("poison")
            .insert(token.clone(), pending.clone());
        pending
    }

    pub fn take(
        &self,
        token: &str,
        session_id: &str,
        tool: &str,
        arguments: &serde_json::Value,
    ) -> Result<PendingConfirmation, String> {
        let mut guard = self.inner.lock().expect("poison");
        let pending = guard
            .remove(token)
            .ok_or_else(|| "unknown confirmation token".to_string())?;
        if pending.expires < Instant::now() {
            return Err("confirmation token expired".into());
        }
        if pending.session_id != session_id {
            return Err("confirmation token session mismatch".into());
        }
        if pending.tool != tool {
            return Err("confirmation token tool mismatch".into());
        }
        if pending.args_hash != hash_args(arguments) {
            return Err("confirmation token args mismatch".into());
        }
        Ok(pending)
    }
}

fn hash_args(v: &serde_json::Value) -> String {
    hex::encode(Sha256::digest(v.to_string().as_bytes()))
}
