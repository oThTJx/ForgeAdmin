//! Signed unsubscribe tokens, opt-out store, and consent / quiet-hour policy.

use crate::preferences::PreferenceStore;
use forge_module_messaging_api::{
    Channel, MessageCategory, MessageIntent, Recipient, RecipientKind,
};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

pub type OptoutFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Claims carried by a signed unsubscribe token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsubscribeClaims {
    pub user_id: String,
    pub channel: Channel,
    /// Tenant the opt-out belongs to (signed, never user-supplied).
    pub tenant_id: String,
}

/// HMAC-SHA256 unsubscribe link signer (`FORGE_MESSAGING_UNSUBSCRIBE_KEY`).
#[derive(Clone)]
pub struct UnsubscribeSigner {
    key: [u8; 32],
    public_url: String,
}

impl UnsubscribeSigner {
    pub fn new(key: [u8; 32], public_url: String) -> Self {
        Self {
            key,
            public_url: public_url.trim_end_matches('/').to_string(),
        }
    }

    /// Derive a 32-byte key from an arbitrary secret string (env / loopback).
    pub fn key_from_secret(secret: &[u8]) -> [u8; 32] {
        let digest = Sha256::digest(secret);
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        out
    }

    pub fn public_url(&self) -> &str {
        &self.public_url
    }

    pub fn sign(&self, tenant_id: &str, user_id: &str, channel: Channel) -> String {
        let mac_hex = self.mac_hex(tenant_id, user_id, channel);
        let payload = format!("v1.{user_id}.{}.{tenant_id}.{mac_hex}", channel.as_str());
        base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            payload.as_bytes(),
        )
    }

    pub fn verify(&self, token: &str) -> Result<UnsubscribeClaims, String> {
        let raw = base64::Engine::decode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            token.trim(),
        )
        .map_err(|_| "invalid unsubscribe token".to_string())?;
        let text = String::from_utf8(raw).map_err(|_| "invalid unsubscribe token".to_string())?;
        let mut parts = text.splitn(5, '.');
        let ver = parts
            .next()
            .ok_or_else(|| "invalid unsubscribe token".to_string())?;
        let user_id = parts
            .next()
            .ok_or_else(|| "invalid unsubscribe token".to_string())?;
        let channel_raw = parts
            .next()
            .ok_or_else(|| "invalid unsubscribe token".to_string())?;
        let tenant_id = parts
            .next()
            .ok_or_else(|| "invalid unsubscribe token".to_string())?;
        let mac_hex = parts
            .next()
            .ok_or_else(|| "invalid unsubscribe token".to_string())?;
        if ver != "v1" || user_id.is_empty() || tenant_id.is_empty() || mac_hex.is_empty() {
            return Err("invalid unsubscribe token".into());
        }
        let channel =
            parse_channel(channel_raw).ok_or_else(|| "invalid unsubscribe token".to_string())?;
        let provided = hex_decode(mac_hex).map_err(|_| "invalid unsubscribe token".to_string())?;
        let mut mac = HmacSha256::new_from_slice(&self.key)
            .map_err(|_| "unsubscribe key invalid".to_string())?;
        mac.update(b"v1\0");
        mac.update(tenant_id.as_bytes());
        mac.update(b"\0");
        mac.update(user_id.as_bytes());
        mac.update(b"\0");
        mac.update(channel.as_str().as_bytes());
        mac.verify_slice(&provided)
            .map_err(|_| "invalid unsubscribe token".to_string())?;
        Ok(UnsubscribeClaims {
            user_id: user_id.to_string(),
            channel,
            tenant_id: tenant_id.to_string(),
        })
    }

    pub fn unsubscribe_url(&self, tenant_id: &str, user_id: &str, channel: Channel) -> String {
        let token = self.sign(tenant_id, user_id, channel);
        format!("{}/messaging/unsubscribe?token={token}", self.public_url)
    }

    fn mac_hex(&self, tenant_id: &str, user_id: &str, channel: Channel) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("HMAC key length");
        mac.update(b"v1\0");
        mac.update(tenant_id.as_bytes());
        mac.update(b"\0");
        mac.update(user_id.as_bytes());
        mac.update(b"\0");
        mac.update(channel.as_str().as_bytes());
        hex_encode(&mac.finalize().into_bytes())
    }
}

fn parse_channel(raw: &str) -> Option<Channel> {
    match raw {
        "email" => Some(Channel::Email),
        "sms" => Some(Channel::Sms),
        "in_app" => Some(Channel::InApp),
        _ => None,
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(raw: &str) -> Result<Vec<u8>, ()> {
    if !raw.len().is_multiple_of(2) {
        return Err(());
    }
    (0..raw.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&raw[i..i + 2], 16).map_err(|_| ()))
        .collect()
}

/// Durable per-recipient / channel marketing opt-out.
pub trait OptoutStore: Send + Sync {
    fn put<'a>(
        &'a self,
        tenant_id: &'a str,
        kind: RecipientKind,
        user_id: &'a str,
        channel: Channel,
        source: &'a str,
        now: u64,
    ) -> OptoutFuture<'a, ()>;
    fn revoke<'a>(
        &'a self,
        tenant_id: &'a str,
        kind: RecipientKind,
        user_id: &'a str,
        channel: Channel,
    ) -> OptoutFuture<'a, bool>;
    fn is_opted_out<'a>(
        &'a self,
        tenant_id: &'a str,
        kind: RecipientKind,
        user_id: &'a str,
        channel: Channel,
    ) -> OptoutFuture<'a, bool>;
}

#[derive(Default)]
pub struct MemoryOptoutStore {
    inner: Mutex<HashSet<(String, String, String, String)>>,
}

impl MemoryOptoutStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl OptoutStore for MemoryOptoutStore {
    fn put<'a>(
        &'a self,
        tenant_id: &'a str,
        kind: RecipientKind,
        user_id: &'a str,
        channel: Channel,
        _source: &'a str,
        _now: u64,
    ) -> OptoutFuture<'a, ()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((
                tenant_id.to_string(),
                kind.as_str().to_string(),
                user_id.to_string(),
                channel.as_str().to_string(),
            ));
        Box::pin(async { Ok(()) })
    }

    fn revoke<'a>(
        &'a self,
        tenant_id: &'a str,
        kind: RecipientKind,
        user_id: &'a str,
        channel: Channel,
    ) -> OptoutFuture<'a, bool> {
        let removed = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&(
                tenant_id.to_string(),
                kind.as_str().to_string(),
                user_id.to_string(),
                channel.as_str().to_string(),
            ));
        Box::pin(async move { Ok(removed) })
    }

    fn is_opted_out<'a>(
        &'a self,
        tenant_id: &'a str,
        kind: RecipientKind,
        user_id: &'a str,
        channel: Channel,
    ) -> OptoutFuture<'a, bool> {
        let found = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&(
                tenant_id.to_string(),
                kind.as_str().to_string(),
                user_id.to_string(),
                channel.as_str().to_string(),
            ));
        Box::pin(async move { Ok(found) })
    }
}

/// Consent / quiet-hour decision for one delivery attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Deliver,
    Defer(u64),
    Skip(String),
}

/// Outbound consent policy (opt-out + preferences + marketing SMS quiet hours).
pub struct MessagingPolicy {
    pub signer: Option<Arc<UnsubscribeSigner>>,
    pub optouts: Arc<dyn OptoutStore>,
    pub preferences: Arc<dyn PreferenceStore>,
    /// Test-only clock override (unix seconds).
    pub now_override: Option<u64>,
}

impl MessagingPolicy {
    pub fn new(signer: Option<Arc<UnsubscribeSigner>>, optouts: Arc<dyn OptoutStore>) -> Self {
        Self {
            signer,
            optouts,
            preferences: Arc::new(crate::preferences::MemoryPreferenceStore::new()),
            now_override: None,
        }
    }

    pub fn with_preferences(mut self, preferences: Arc<dyn PreferenceStore>) -> Self {
        self.preferences = preferences;
        self
    }

    pub fn clock(&self) -> u64 {
        self.now_override.unwrap_or_else(unix_now)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn policy_check(
        &self,
        channel: Channel,
        tenant_id: &str,
        kind: RecipientKind,
        user_id: &str,
        _address: &str,
        category: MessageCategory,
        intent: MessageIntent,
        now: u64,
    ) -> Result<Decision, String> {
        // Order: suppression (elsewhere) → optout(marketing) → preference → template.
        if intent.is_marketing()
            && self
                .optouts
                .is_opted_out(tenant_id, kind, user_id, channel)
                .await?
        {
            return Ok(Decision::Skip("opted_out".into()));
        }
        let recipient = Recipient {
            kind,
            id: user_id.to_string(),
            data_scope: forge_module_messaging_api::InboxDataScope::Tenant,
            tenant_id: tenant_id.to_string(),
        };
        if self
            .preferences
            .is_denied(&recipient, category, channel)
            .await?
        {
            return Ok(Decision::Skip("preference_denied".into()));
        }
        if intent.is_marketing() && channel == Channel::Sms && !marketing_sms_window_open(now) {
            return Ok(Decision::Defer(next_marketing_sms_open(now)));
        }
        Ok(Decision::Deliver)
    }

    /// Marketing email and marketing SMS Link opt-out both need a configured
    /// unsubscribe signer (`FORGE_MESSAGING_UNSUBSCRIBE_KEY` + `FORGE_PUBLIC_URL`).
    pub fn require_signer_for_marketing(
        &self,
        channels: &[Channel],
        intent: MessageIntent,
    ) -> Result<(), String> {
        if !intent.is_marketing() || self.signer.is_some() {
            return Ok(());
        }
        if channels.contains(&Channel::Email) {
            return Err(
                "marketing email requires FORGE_MESSAGING_UNSUBSCRIBE_KEY and FORGE_PUBLIC_URL"
                    .into(),
            );
        }
        if channels.contains(&Channel::Sms) {
            return Err(
                "marketing SMS Link opt-out requires FORGE_MESSAGING_UNSUBSCRIBE_KEY and FORGE_PUBLIC_URL"
                    .into(),
            );
        }
        Ok(())
    }
}

/// Marketing SMS may only send 08:00–21:00 Asia/Shanghai (UTC+8, no DST).
pub fn marketing_sms_window_open(now_unix: u64) -> bool {
    let hour = shanghai_hour(now_unix);
    (8..21).contains(&hour)
}

/// Next 08:00 Asia/Shanghai as unix seconds.
pub fn next_marketing_sms_open(now_unix: u64) -> u64 {
    let shanghai = now_unix + 8 * 3600;
    let day_start = shanghai - (shanghai % 86_400);
    let today_8 = day_start + 8 * 3600;
    let open_shanghai = if shanghai < today_8 {
        today_8
    } else {
        today_8 + 86_400
    };
    open_shanghai.saturating_sub(8 * 3600)
}

fn shanghai_hour(now_unix: u64) -> u32 {
    let shanghai = now_unix + 8 * 3600;
    ((shanghai % 86_400) / 3600) as u32
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(feature = "postgres")]
pub use pg::PgOptoutStore;

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;

    pub struct PgOptoutStore {
        db: PgDatabase,
    }

    impl PgOptoutStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl OptoutStore for PgOptoutStore {
        fn put<'a>(
            &'a self,
            tenant_id: &'a str,
            kind: RecipientKind,
            user_id: &'a str,
            channel: Channel,
            source: &'a str,
            now: u64,
        ) -> OptoutFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO messaging_optouts
                       (tenant_id, recipient_kind, user_id, channel, source, created_at)
                     VALUES ($1, $2, $3, $4, $5, $6)
                     ON CONFLICT (tenant_id, recipient_kind, user_id, channel) DO UPDATE
                     SET source = EXCLUDED.source, created_at = EXCLUDED.created_at",
                )
                .bind(tenant_id)
                .bind(kind.as_str())
                .bind(user_id)
                .bind(channel.as_str())
                .bind(source)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn revoke<'a>(
            &'a self,
            tenant_id: &'a str,
            kind: RecipientKind,
            user_id: &'a str,
            channel: Channel,
        ) -> OptoutFuture<'a, bool> {
            Box::pin(async move {
                let n = sqlx::query(
                    "DELETE FROM messaging_optouts
                     WHERE tenant_id = $1 AND recipient_kind = $2 AND user_id = $3
                       AND channel = $4",
                )
                .bind(tenant_id)
                .bind(kind.as_str())
                .bind(user_id)
                .bind(channel.as_str())
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?
                .rows_affected();
                Ok(n > 0)
            })
        }

        fn is_opted_out<'a>(
            &'a self,
            tenant_id: &'a str,
            kind: RecipientKind,
            user_id: &'a str,
            channel: Channel,
        ) -> OptoutFuture<'a, bool> {
            Box::pin(async move {
                let row: Option<(String,)> = sqlx::query_as(
                    "SELECT user_id FROM messaging_optouts
                     WHERE tenant_id = $1 AND recipient_kind = $2 AND user_id = $3
                       AND channel = $4",
                )
                .bind(tenant_id)
                .bind(kind.as_str())
                .bind(user_id)
                .bind(channel.as_str())
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.is_some())
            })
        }
    }
}
