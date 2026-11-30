//! Image CAPTCHA: short-lived, single-use challenges for the login form.
//!
//! Challenge codes live in a store (memory for tests, Postgres in product) so
//! multiple API instances validate the same challenge. `/auth/captcha` issues a
//! challenge; `/auth/login` consumes it exactly once.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub const CAPTCHA_TTL_SECS: u64 = 5 * 60;
const CAPTCHA_CHARS: u32 = 4;
const IMAGE_WIDTH: u32 = 160;
const IMAGE_HEIGHT: u32 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptchaChallenge {
    pub id: String,
    pub code: String,
    pub expires_at_unix: u64,
}

pub type CaptchaFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait CaptchaStore: Send + Sync {
    fn save<'a>(&'a self, challenge: CaptchaChallenge) -> CaptchaFuture<'a, ()>;
    /// Returns the code and deletes the challenge (single use); `None` when
    /// missing, expired, or already consumed.
    fn consume<'a>(&'a self, id: &'a str, now: u64) -> CaptchaFuture<'a, Option<String>>;
}

#[derive(Default)]
pub struct MemoryCaptchaStore {
    inner: Mutex<HashMap<String, (String, u64)>>,
}

impl MemoryCaptchaStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CaptchaStore for MemoryCaptchaStore {
    fn save<'a>(&'a self, challenge: CaptchaChallenge) -> CaptchaFuture<'a, ()> {
        let now = challenge.expires_at_unix.saturating_sub(CAPTCHA_TTL_SECS);
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, (_, expires)| *expires >= now);
        map.insert(challenge.id, (challenge.code, challenge.expires_at_unix));
        Box::pin(async { Ok(()) })
    }

    fn consume<'a>(&'a self, id: &'a str, now: u64) -> CaptchaFuture<'a, Option<String>> {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match map.remove(id) {
            Some((code, expires)) if expires >= now => Box::pin(async move { Ok(Some(code)) }),
            _ => Box::pin(async { Ok(None) }),
        }
    }
}

/// Render a new challenge: returns the plaintext code and a base64 PNG.
pub fn new_challenge() -> Option<(String, String)> {
    let mut captcha = captcha::Captcha::new();
    captcha
        .add_chars(CAPTCHA_CHARS)
        .apply_filter(captcha::filters::Noise::new(0.3))
        .apply_filter(captcha::filters::Grid::new(10, 10))
        .view(IMAGE_WIDTH, IMAGE_HEIGHT);
    let code = captcha.chars_as_string();
    let image_base64 = captcha.as_base64()?;
    Some((code, image_base64))
}

/// DI singleton: the store plus whether login must present a captcha.
pub struct CaptchaSettings {
    pub store: Arc<dyn CaptchaStore>,
    pub required: bool,
}

impl CaptchaSettings {
    pub fn new(store: Arc<dyn CaptchaStore>, required: bool) -> Self {
        Self { store, required }
    }
}

#[cfg(feature = "redis")]
pub use redis_store::RedisCaptchaStore;

#[cfg(feature = "redis")]
mod redis_store {
    use super::{CaptchaChallenge, CaptchaFuture, CaptchaStore};
    use redis::aio::ConnectionManager;
    use redis::AsyncCommands;

    /// Challenges in Redis: `SET EX` on save, `GETDEL` on consume (single use).
    #[derive(Clone)]
    pub struct RedisCaptchaStore {
        conn: ConnectionManager,
        prefix: String,
    }

    impl RedisCaptchaStore {
        pub async fn connect(url: &str, prefix: impl Into<String>) -> Result<Self, String> {
            let client = redis::Client::open(url).map_err(|e| e.to_string())?;
            let conn = ConnectionManager::new(client)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Self {
                conn,
                prefix: prefix.into(),
            })
        }

        fn key(&self, id: &str) -> String {
            format!("{}:captcha:{}", self.prefix, id)
        }
    }

    impl CaptchaStore for RedisCaptchaStore {
        fn save<'a>(&'a self, challenge: CaptchaChallenge) -> CaptchaFuture<'a, ()> {
            Box::pin(async move {
                let mut conn = self.conn.clone();
                let ttl = challenge.expires_at_unix.saturating_sub(unix_now()).max(1);
                let _: () = conn
                    .set_ex(self.key(&challenge.id), challenge.code, ttl)
                    .await
                    .map_err(|e| format!("redis: {e}"))?;
                Ok(())
            })
        }

        fn consume<'a>(&'a self, id: &'a str, _now: u64) -> CaptchaFuture<'a, Option<String>> {
            let key = self.key(id);
            Box::pin(async move {
                let mut conn = self.conn.clone();
                // TTL enforces expiry; GETDEL enforces single use.
                let code: Option<String> = redis::cmd("GETDEL")
                    .arg(&key)
                    .query_async(&mut conn)
                    .await
                    .map_err(|e| format!("redis: {e}"))?;
                Ok(code)
            })
        }
    }

    fn unix_now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgCaptchaStore;
#[cfg(feature = "postgres")]
pub use pg::SCHEMA_SQL as PG_CAPTCHA_SCHEMA_SQL;

#[cfg(feature = "postgres")]
mod pg {
    use super::{CaptchaChallenge, CaptchaFuture, CaptchaStore};
    use forge_data_postgres::PgDatabase;

    pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_captchas (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL,
    expires_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS forge_captchas_expires_idx ON forge_captchas(expires_at);
"#;

    pub struct PgCaptchaStore {
        db: PgDatabase,
    }

    impl PgCaptchaStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl CaptchaStore for PgCaptchaStore {
        fn save<'a>(&'a self, challenge: CaptchaChallenge) -> CaptchaFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO forge_captchas (id, code, expires_at) VALUES ($1, $2, $3)
                     ON CONFLICT (id) DO UPDATE SET code = EXCLUDED.code, expires_at = EXCLUDED.expires_at",
                )
                .bind(&challenge.id)
                .bind(&challenge.code)
                .bind(challenge.expires_at_unix as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                // Opportunistic cleanup keeps the table bounded without a sweeper.
                let _ = sqlx::query("DELETE FROM forge_captchas WHERE expires_at < $1")
                    .bind(
                        challenge
                            .expires_at_unix
                            .saturating_sub(super::CAPTCHA_TTL_SECS) as i64,
                    )
                    .execute(self.db.pool())
                    .await;
                Ok(())
            })
        }

        fn consume<'a>(&'a self, id: &'a str, now: u64) -> CaptchaFuture<'a, Option<String>> {
            Box::pin(async move {
                let row: Option<(String, i64)> = sqlx::query_as(
                    "DELETE FROM forge_captchas WHERE id = $1 RETURNING code, expires_at",
                )
                .bind(id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.and_then(|(code, expires)| (expires as u64 >= now).then_some(code)))
            })
        }
    }
}
